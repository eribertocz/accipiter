//! A test implementation of the storage interface, invented events and the checks of a chain.

#![allow(dead_code, reason = "each test file uses a part of the helpers")]

pub mod expiring;
pub mod raw;
pub mod reading;
pub mod seals;
pub mod tsa;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::future::{Future, poll_fn, ready};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};
use std::time::Duration;

use accipiter_audit::{
    AuditEvent, AuditLog, GroupCommit, MasterKey, RecordedIdentity, RequestContext, RequestStart,
    SealedContent, Sealing, SecurityContext, Status, SystemAction, SystemEvent,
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
use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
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
    /// The stored objects but the period keys, in key order.
    pub fn stored(&self) -> Vec<(ObjectKey, Vec<u8>)> {
        let keys = ObjectKey::new("audit-keys").unwrap();
        self.objects
            .lock()
            .unwrap()
            .iter()
            .filter(|(key, _)| !key.is_under(&keys))
            .map(|(key, bytes)| (key.clone(), bytes.clone()))
            .collect()
    }

    /// The stored period keys, `audit-keys/...`, in key order (AUD-5.2a).
    pub fn period_keys(&self) -> Vec<(ObjectKey, Vec<u8>)> {
        let keys = ObjectKey::new("audit-keys").unwrap();
        self.objects
            .lock()
            .unwrap()
            .iter()
            .filter(|(key, _)| key.is_under(&keys))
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

/// The version of an object: the SHA-256 of its content, as an entity tag.
fn version_of(bytes: &[u8]) -> Version {
    let mut tag = String::new();
    for byte in digest(&SHA256, bytes).as_ref() {
        write!(tag, "{byte:02x}").unwrap();
    }
    Version::new(Some(tag), None)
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
        let version = version_of(&bytes);
        objects.insert(key.clone(), bytes);
        if store.lose_confirmation.swap(false, Ordering::SeqCst) {
            return Err(StoreError::Unavailable);
        }
        Ok(ConditionalWrite::Written(version))
    }

    fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        self.0.updates.fetch_add(1, Ordering::SeqCst);
        let written = self.0.available().map(|()| {
            let mut objects = self.0.objects.lock().unwrap();
            match objects.get(key) {
                Some(current) if version_of(current) == *expected => {
                    let version = version_of(&bytes);
                    objects.insert(key.clone(), bytes);
                    ConditionalWrite::Written(version)
                }
                _ => ConditionalWrite::Rejected,
            }
        });
        ready(written)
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

pub type TestLog = AuditLog<Shared, Time, Time>;

/// A log, its store and its time.
pub struct Bench {
    pub store: Arc<MemoryStore>,
    pub time: Arc<TestTime>,
    pub log: Arc<TestLog>,
}

/// The invented master key of the tests (AUD-5.2a).
pub const MASTER: [u8; 32] = [0x5a; 32];

/// Sealing with [`MASTER`] and a randomness seeded with `seed`.
pub fn sealing(seed: u64) -> Sealing {
    Sealing::new(
        MasterKey::new(MASTER),
        Arc::new(SeededRandomness::new(seed)),
    )
}

/// A log over a new store, at [`NOW`], with the group commit of `settings`.
pub fn bench(settings: GroupCommit) -> Bench {
    let store = Arc::new(MemoryStore::default());
    let time = Arc::new(TestTime::new());
    let log = log_over(&store, &time, 7, settings);
    Bench {
        store,
        time,
        log: Arc::new(log),
    }
}

/// A log over `store` at the time `time`, its randomness seeded with `seed`.
pub fn log_over(
    store: &Arc<MemoryStore>,
    time: &Arc<TestTime>,
    seed: u64,
    settings: GroupCommit,
) -> TestLog {
    AuditLog::with_group_commit(
        Shared(Arc::clone(store), Time(Arc::clone(time))),
        Time(Arc::clone(time)),
        Time(Arc::clone(time)),
        sealing(seed),
        settings,
    )
    .unwrap()
}

/// A log of a new replica, with the chain drawn from `seed`, over `store` at the instants of
/// `time`, whose groups leave as soon as nothing is in flight.
pub fn replica_log(store: &Arc<MemoryStore>, time: &Arc<TestTime>, seed: u64) -> Arc<TestLog> {
    Arc::new(log_over(
        store,
        time,
        seed,
        GroupCommit::new(0, 256, 2_000).unwrap(),
    ))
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
        action: None,
    }
}

pub fn start(number: u16) -> AuditEvent {
    AuditEvent::RequestStart(Box::new(RequestStart {
        context: context(number),
        pinned: None,
        asked: None,
        plan: None,
        sealed: None,
    }))
}

/// An invented request with a filter value and a session ticket.
pub fn request() -> accipiter_contracts::documents::request::Request {
    accipiter_contracts::read_value(&serde_json::json!({
        "contract": "accipiter.request",
        "contract_version": "1.0.0",
        "query": {"metrics": ["revenue"], "where": "orders.zone = 'filter-value-south-4410'"},
        "session": "ticket-value-never-stored.payload.signature"
    }))
    .unwrap()
}

/// A start record of request `number` with its sealed content (AUD-3.2).
pub fn sealed_start(number: u16) -> AuditEvent {
    let content = SealedContent::new(&request(), SecurityContext::of(&identity())).unwrap();
    AuditEvent::RequestStart(Box::new(RequestStart {
        context: context(number),
        pinned: None,
        asked: None,
        plan: None,
        sealed: Some(content),
    }))
}

/// Standard base64 with padding, decoded (RFC 4648, section 4).
pub fn base64_decode(text: &str) -> Vec<u8> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bytes = Vec::new();
    let (mut bits, mut count) = (0_u32, 0_u32);
    for symbol in text.trim_end_matches('=').bytes() {
        let position = ALPHABET.iter().position(|c| *c == symbol).unwrap();
        let value = u32::try_from(position).unwrap();
        bits = (bits << 6) | value;
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push(u8::try_from((bits >> count) & 0xff).unwrap());
            bits &= (1 << count) - 1;
        }
    }
    bytes
}

/// AES-256-GCM decryption of `ciphertext` with `key`, `nonce` and `associated`; `None` when it
/// does not decrypt.
pub fn decrypt(key: &[u8], nonce: &str, ciphertext: &str, associated: &str) -> Option<Vec<u8>> {
    let nonce: [u8; 12] = base64_decode(nonce).try_into().unwrap();
    let mut in_out = base64_decode(ciphertext);
    let key = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).unwrap());
    let clear = key
        .open_in_place(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(associated.as_bytes()),
            &mut in_out,
        )
        .ok()?;
    Some(clear.to_vec())
}

/// The key of `period` stored in `store`, unwrapped with [`MASTER`] (AUD-5.2a).
pub fn period_key(store: &MemoryStore, period: &str) -> Vec<u8> {
    let key = ObjectKey::new(&format!("audit-keys/{period}.json")).unwrap();
    let bytes = store.objects.lock().unwrap()[&key].clone();
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(document["period"], period);
    decrypt(
        &MASTER,
        document["nonce"].as_str().unwrap(),
        document["wrapped"].as_str().unwrap(),
        &format!("accipiter.audit_period_key:{period}"),
    )
    .unwrap()
}

/// The clear content of the sealed part of `record`, decrypted with `key` as if it were the
/// record `<chain_id>:<seq>` named `name`; `None` when it does not decrypt (AUD-5.2b).
pub fn open_sealed(key: &[u8], record: &Map<String, Value>, name: &str) -> Option<Value> {
    let sealed = &record["sealed"];
    let clear = decrypt(
        key,
        sealed["nonce"].as_str().unwrap(),
        sealed["ciphertext"].as_str().unwrap(),
        name,
    )?;
    Some(serde_json::from_slice(&clear).unwrap())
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
