//! A test implementation of the storage interface, invented events and the checks of a chain.

#![allow(dead_code, reason = "each test file uses a part of the helpers")]

pub mod raw;
pub mod reading;
pub mod seals;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::future::{Future, poll_fn, ready};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};
use std::time::Duration;

use accipiter_audit::{
    AuditEvent, AuditLog, GroupCommit, RecordedIdentity, RequestContext, RequestStart, Status,
    SystemAction, SystemEvent,
};
use accipiter_contracts::RequestId;
use accipiter_contracts::canonical::canonical_json;
use accipiter_contracts::common::{Door, Lane};
use accipiter_contracts::documents::audit_record::{AuditRecord, Purpose};
use accipiter_ports::{
    AuditWait, Clock, ConditionalWrite, DurableExpiryStore, Identity, IssuerId, MonotonicInstant,
    ObjectEntry, ObjectKey, ObjectStore, PortFuture, Scope, SeededRandomness, StoreError,
    StoredObject, Subject, TestClock, UserType, UtcTimestamp, Version,
};
use aws_lc_rs::digest::{SHA256, digest};
use serde_json::{Map, Value};

/// 2026-11-28T12:00:03.100000999Z, in nanoseconds since the Unix epoch.
pub const NOW: i128 = 1_795_867_203_100_000_999;

/// Runs `future` on a runtime of one thread, where the writer of the log runs too.
pub fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

/// A clock and its waits, which advance only when the test tells them to (CFS-3.11).
pub struct TestTime {
    clock: TestClock,
    alarms: Mutex<Vec<(MonotonicInstant, Arc<Mutex<Alarm>>)>>,
}

/// Whether a wait is over, and who to wake when it is.
#[derive(Default)]
struct Alarm {
    rung: bool,
    waker: Option<Waker>,
}

fn ring(alarm: &Mutex<Alarm>) {
    let waker = {
        let mut alarm = alarm.lock().unwrap();
        alarm.rung = true;
        alarm.waker.take()
    };
    if let Some(waker) = waker {
        waker.wake();
    }
}

impl TestTime {
    fn new() -> Self {
        Self {
            clock: TestClock::new(UtcTimestamp::from_unix_nanoseconds(NOW)),
            alarms: Mutex::new(Vec::new()),
        }
    }

    /// The time elapsed since the test started.
    pub fn elapsed(&self) -> Duration {
        self.clock.now_monotonic().since_origin()
    }

    /// Moves the clock forward by `duration` and ends every wait whose deadline has passed.
    pub fn advance(&self, duration: Duration) {
        self.clock.advance(duration);
        let now = self.clock.now_monotonic();
        let mut alarms = self.alarms.lock().unwrap();
        let (due, pending) = alarms.drain(..).partition(|(deadline, _)| *deadline <= now);
        *alarms = pending;
        drop(alarms);
        for (_, alarm) in due {
            ring(&alarm);
        }
    }
}

/// The clock of the log, shared with the test.
#[derive(Clone)]
pub struct Time(pub Arc<TestTime>);

impl Clock for Time {
    fn now_utc(&self) -> UtcTimestamp {
        self.0.clock.now_utc()
    }

    fn now_monotonic(&self) -> MonotonicInstant {
        self.0.clock.now_monotonic()
    }
}

impl AuditWait for Time {
    fn wait(&self, duration: Duration) -> PortFuture<'_, ()> {
        let alarm = Arc::new(Mutex::new(Alarm::default()));
        if duration.is_zero() {
            ring(&alarm);
        } else {
            let deadline = MonotonicInstant::from_origin(self.0.elapsed() + duration);
            self.0
                .alarms
                .lock()
                .unwrap()
                .push((deadline, Arc::clone(&alarm)));
        }
        Box::pin(poll_fn(move |context| {
            let mut alarm = alarm.lock().unwrap();
            if alarm.rung {
                return Poll::Ready(());
            }
            alarm.waker = Some(context.waker().clone());
            Poll::Pending
        }))
    }
}

/// An in-memory place that honors "only if absent", and that a test can take down, slow down
/// or make lose the confirmation of a write.
#[derive(Default)]
pub struct MemoryStore {
    pub objects: Mutex<BTreeMap<ObjectKey, Vec<u8>>>,
    pub down: AtomicBool,
    pub lose_confirmation: AtomicBool,
    /// How long a write takes, by the test clock, before the store answers it.
    pub delay: Mutex<Duration>,
    pub updates: AtomicUsize,
    pub creates: AtomicUsize,
    /// Every key deleted, in order (AUD-9.9).
    pub deleted: Mutex<Vec<ObjectKey>>,
    /// Deletes of keys that start with this text fail.
    pub refuse_deletes: Mutex<Option<String>>,
}

impl MemoryStore {
    pub fn stored(&self) -> Vec<(ObjectKey, Vec<u8>)> {
        self.objects
            .lock()
            .unwrap()
            .iter()
            .map(|(key, bytes)| (key.clone(), bytes.clone()))
            .collect()
    }

    pub fn slow_down(&self, delay: Duration) {
        *self.delay.lock().unwrap() = delay;
    }

    fn available(&self) -> Result<(), StoreError> {
        if self.down.load(Ordering::SeqCst) {
            Err(StoreError::Unavailable)
        } else {
            Ok(())
        }
    }
}

/// The store, shared between the log and the test, slowed down by the test clock.
#[derive(Clone)]
pub struct Shared(pub Arc<MemoryStore>, pub Time);

impl ObjectStore for Shared {
    async fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> Result<ConditionalWrite, StoreError> {
        let store = &self.0;
        store.creates.fetch_add(1, Ordering::SeqCst);
        let delay = *store.delay.lock().unwrap();
        self.1.wait(delay).await;
        store.available()?;
        let mut objects = store.objects.lock().unwrap();
        if objects.contains_key(key) {
            return Ok(ConditionalWrite::Rejected);
        }
        objects.insert(key.clone(), bytes);
        if store.lose_confirmation.swap(false, Ordering::SeqCst) {
            return Err(StoreError::Unavailable);
        }
        Ok(ConditionalWrite::Written(version_of(&bytes_of(
            &objects, key,
        ))))
    }

    fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        self.0.updates.fetch_add(1, Ordering::SeqCst);
        let outcome = self.0.available().map(|()| {
            let mut objects = self.0.objects.lock().unwrap();
            match objects.get(key) {
                Some(stored) if version_of(stored) == *expected => {
                    let version = version_of(&bytes);
                    objects.insert(key.clone(), bytes);
                    ConditionalWrite::Written(version)
                }
                _ => ConditionalWrite::Rejected,
            }
        });
        ready(outcome)
    }

    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<StoredObject>, StoreError>> + Send {
        let found = self.0.available().map(|()| {
            self.0
                .objects
                .lock()
                .unwrap()
                .get(key)
                .map(|bytes| StoredObject {
                    bytes: bytes.clone(),
                    version: version_of(bytes),
                })
        });
        ready(found)
    }

    fn list(
        &self,
        prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StoreError>> + Send {
        let listed = self.0.available().map(|()| {
            self.0
                .objects
                .lock()
                .unwrap()
                .iter()
                .filter(|(key, _)| prefix.is_none_or(|prefix| key.is_under(prefix)))
                .map(|(key, bytes)| ObjectEntry {
                    key: key.clone(),
                    size: bytes.len() as u64,
                })
                .collect()
        });
        ready(listed)
    }
}

/// The deletion of the expiry's durable place (AUD-9.9); a test can make it fail.
impl DurableExpiryStore for Shared {
    fn delete(&self, key: &ObjectKey) -> impl Future<Output = Result<(), StoreError>> + Send {
        let refused = self
            .0
            .refuse_deletes
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|prefix| key.as_str().starts_with(prefix.as_str()));
        let outcome = self.0.available().and_then(|()| {
            if refused {
                return Err(StoreError::Unavailable);
            }
            self.0.objects.lock().unwrap().remove(key);
            self.0.deleted.lock().unwrap().push(key.clone());
            Ok(())
        });
        ready(outcome)
    }
}

/// The version of an object: the SHA-256 of its bytes as its entity tag.
fn version_of(bytes: &[u8]) -> Version {
    Version::new(Some(sha256_hex(bytes)), None)
}

fn bytes_of(objects: &BTreeMap<ObjectKey, Vec<u8>>, key: &ObjectKey) -> Vec<u8> {
    objects.get(key).cloned().unwrap_or_default()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut text = String::new();
    for byte in digest(&SHA256, bytes).as_ref() {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

pub type TestLog = AuditLog<Shared, Time, Time>;

/// A log, its store and its time.
pub struct Bench {
    pub store: Arc<MemoryStore>,
    pub time: Arc<TestTime>,
    pub log: Arc<TestLog>,
}

/// A log over a new store, at [`NOW`], with the group commit of `settings`.
pub fn bench(settings: GroupCommit) -> Bench {
    let store = Arc::new(MemoryStore::default());
    let time = Arc::new(TestTime::new());
    let log = AuditLog::with_group_commit(
        Shared(Arc::clone(&store), Time(Arc::clone(&time))),
        Time(Arc::clone(&time)),
        Time(Arc::clone(&time)),
        &SeededRandomness::new(7),
        settings,
    )
    .unwrap();
    Bench {
        store,
        time,
        log: Arc::new(log),
    }
}

/// A log of a new replica, with the chain drawn from `seed`, over `store` at the instants of
/// `time`, whose groups leave as soon as nothing is in flight.
pub fn replica_log(store: &Arc<MemoryStore>, time: &Arc<TestTime>, seed: u64) -> Arc<TestLog> {
    let log = AuditLog::with_group_commit(
        Shared(Arc::clone(store), Time(Arc::clone(time))),
        Time(Arc::clone(time)),
        Time(Arc::clone(time)),
        &SeededRandomness::new(seed),
        GroupCommit::new(0, 256, 2_000).unwrap(),
    )
    .unwrap();
    Arc::new(log)
}

/// A new clock and its waits, at [`NOW`].
pub fn test_time() -> Arc<TestTime> {
    Arc::new(TestTime::new())
}

/// A log over a new store, at [`NOW`], whose groups leave as soon as nothing is in flight.
pub fn new_log() -> (Arc<MemoryStore>, TestLog) {
    let Bench { store, log, .. } = bench(GroupCommit::new(0, 256, 2_000).unwrap());
    (store, Arc::into_inner(log).unwrap())
}

/// Lets every task of the runtime run until it waits.
pub async fn settle() {
    for _ in 0..64 {
        tokio::task::yield_now().await;
    }
}

pub fn request_id(number: u16) -> RequestId {
    RequestId::parse(&format!("0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f{number:04x}")).unwrap()
}

/// An invented identity, with an attribute value and a token identifier.
pub fn identity() -> Identity {
    Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new("u-123".to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: accipiter_ports::Lane::new("screen".to_owned()),
        scopes: BTreeSet::from([Scope::Query]),
        roles: BTreeSet::from(["zone_analyst".to_owned()]),
        attributes: BTreeMap::from([(
            "zone".to_owned(),
            Value::String("attribute-value-north-7731".to_owned()),
        )]),
        actor: Some("ceyx".to_owned()),
        token_id: Some("jti-0001".to_owned()),
        expires_at: UtcTimestamp::from_unix_nanoseconds(NOW),
    }
}

pub fn context(number: u16) -> RequestContext {
    RequestContext {
        request_id: request_id(number),
        purpose: Purpose::Query,
        door: Door::Api,
        lane: Some(Lane::Screen),
        identity: Some(RecordedIdentity::from(&identity())),
        session_id: None,
    }
}

pub fn start(number: u16) -> AuditEvent {
    AuditEvent::RequestStart(RequestStart {
        context: context(number),
        pinned: None,
        asked: None,
        plan: None,
    })
}

pub fn shutdown() -> AuditEvent {
    AuditEvent::System(SystemEvent {
        action: SystemAction::Shutdown,
        status: Status::Ok,
    })
}

/// The records of a stored object: the canonical array of a group (AUD-6.5).
pub fn group_records(bytes: &[u8]) -> Vec<Map<String, Value>> {
    let Value::Array(values) = serde_json::from_slice(bytes).unwrap() else {
        panic!("a group is an array");
    };
    assert!(!values.is_empty(), "a group holds a record");
    values
        .into_iter()
        .map(|value| match value {
            Value::Object(record) => record,
            other => panic!("not an object: {other}"),
        })
        .collect()
}

/// The stored records, in key order, as JSON objects.
pub fn records(store: &MemoryStore) -> Vec<Map<String, Value>> {
    store
        .stored()
        .into_iter()
        .flat_map(|(_, bytes)| group_records(&bytes))
        .collect()
}

/// The number of records of each stored group, in key order.
pub fn group_sizes(store: &MemoryStore) -> Vec<usize> {
    store
        .stored()
        .iter()
        .map(|(_, bytes)| group_records(bytes).len())
        .collect()
}

/// `sha256:` and the lower-case hexadecimal SHA-256 of the canonical form without `hash`.
pub fn recomputed_hash(record: &Map<String, Value>) -> String {
    let mut without = record.clone();
    without.remove("hash");
    let canonical = canonical_json(&Value::Object(without)).unwrap();
    let mut text = String::from("sha256:");
    for byte in digest(&SHA256, canonical.as_bytes()).as_ref() {
        write!(text, "{byte:02x}").unwrap();
    }
    text
}

/// Checks the profile of AUD-3.5 and AUD-6.5 on every stored group of `log`: the key of its
/// first record, the canonical form of the array, the contract, `seq` from 1 with no gap,
/// `prev_hash` and `hash`.
pub fn check_chain(store: &MemoryStore, log: &TestLog) -> Vec<Map<String, Value>> {
    let chain_id = log.chain_id().to_string();
    let mut previous: Option<String> = None;
    let mut records = Vec::new();
    for (key, bytes) in store.stored() {
        let first = records.len() as u64 + 1;
        assert_eq!(key.as_str(), format!("audit/{chain_id}/{first:020}.json"));
        let canonical = canonical_json(&serde_json::from_slice(&bytes).unwrap()).unwrap();
        assert_eq!(canonical.as_bytes(), bytes.as_slice(), "canonical form");
        for record in group_records(&bytes) {
            let seq = records.len() as u64 + 1;
            accipiter_contracts::read_value::<AuditRecord>(&Value::Object(record.clone())).unwrap();
            assert_eq!(record["chain_id"], chain_id);
            assert_eq!(record["seq"], seq);
            assert_eq!(record["prev_hash"], serde_json::json!(previous));
            let hash = record["hash"].as_str().unwrap().to_owned();
            assert_eq!(hash, recomputed_hash(&record));
            assert!(!record.contains_key("sealed"));
            previous = Some(hash);
            records.push(record);
        }
    }
    records
}
