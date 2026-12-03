//! A test implementation of the storage interface, invented events and the checks of a chain.

#![allow(dead_code, reason = "each test file uses a part of the helpers")]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::future::{Future, poll_fn, ready};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Poll;

use accipiter_audit::{
    AuditEvent, AuditLog, RecordedIdentity, RequestContext, RequestStart, Status, SystemAction,
    SystemEvent,
};
use accipiter_contracts::RequestId;
use accipiter_contracts::canonical::canonical_json;
use accipiter_contracts::common::{Door, Lane};
use accipiter_contracts::documents::audit_record::{AuditRecord, Purpose};
use accipiter_ports::{
    ConditionalWrite, Identity, IssuerId, ObjectEntry, ObjectKey, ObjectStore, Scope,
    SeededRandomness, StoreError, StoredObject, Subject, TestClock, UserType, UtcTimestamp,
    Version,
};
use aws_lc_rs::digest::{SHA256, digest};
use serde_json::{Map, Value};

/// 2026-11-28T12:00:03.100000999Z, in nanoseconds since the Unix epoch.
pub const NOW: i128 = 1_795_867_203_100_000_999;

pub fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

/// An in-memory place that honors "only if absent", and that a test can take down, hold or
/// make lose the confirmation of a write.
#[derive(Default)]
pub struct MemoryStore {
    pub objects: Mutex<BTreeMap<ObjectKey, Vec<u8>>>,
    pub down: AtomicBool,
    pub held: AtomicBool,
    pub lose_confirmation: AtomicBool,
    pub updates: AtomicUsize,
    pub creates: AtomicUsize,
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

    fn available(&self) -> Result<(), StoreError> {
        if self.down.load(Ordering::SeqCst) {
            Err(StoreError::Unavailable)
        } else {
            Ok(())
        }
    }
}

/// The store, shared between the log and the test.
#[derive(Clone, Default)]
pub struct Shared(pub Arc<MemoryStore>);

impl ObjectStore for Shared {
    async fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> Result<ConditionalWrite, StoreError> {
        let store = &self.0;
        poll_fn(|_| {
            if store.held.load(Ordering::SeqCst) {
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        })
        .await;
        store.creates.fetch_add(1, Ordering::SeqCst);
        store.available()?;
        let mut objects = store.objects.lock().unwrap();
        if objects.contains_key(key) {
            return Ok(ConditionalWrite::Rejected);
        }
        objects.insert(key.clone(), bytes);
        if store.lose_confirmation.swap(false, Ordering::SeqCst) {
            return Err(StoreError::Unavailable);
        }
        Ok(ConditionalWrite::Written(Version::new(None, None)))
    }

    fn update(
        &self,
        _key: &ObjectKey,
        _bytes: Vec<u8>,
        _expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        self.0.updates.fetch_add(1, Ordering::SeqCst);
        ready(Err(StoreError::Unavailable))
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
                    version: Version::new(None, None),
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

pub type TestLog = AuditLog<Shared, TestClock>;

/// A log over a new store, at [`NOW`].
pub fn new_log() -> (Arc<MemoryStore>, TestLog) {
    let store = Shared::default();
    let memory = Arc::clone(&store.0);
    let clock = TestClock::new(UtcTimestamp::from_unix_nanoseconds(NOW));
    let log = AuditLog::new(store, clock, &SeededRandomness::new(7)).unwrap();
    (memory, log)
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

/// The stored records, in key order, as JSON objects.
pub fn records(store: &MemoryStore) -> Vec<Map<String, Value>> {
    store
        .stored()
        .into_iter()
        .map(|(_, bytes)| match serde_json::from_slice(&bytes).unwrap() {
            Value::Object(record) => record,
            other => panic!("not an object: {other}"),
        })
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

/// Checks the profile of AUD-3.5 on every stored record of `log`: the key layout, the
/// canonical form, the contract, `seq` from 1 with no gap, `prev_hash` and `hash`.
pub fn check_chain(store: &MemoryStore, log: &TestLog) -> Vec<Map<String, Value>> {
    let chain_id = log.chain_id().to_string();
    let mut previous: Option<String> = None;
    let mut records = Vec::new();
    for (index, (key, bytes)) in store.stored().into_iter().enumerate() {
        let seq = index as u64 + 1;
        assert_eq!(key.as_str(), format!("audit/{chain_id}/{seq:020}.json"));
        let Value::Object(record) = serde_json::from_slice(&bytes).unwrap() else {
            panic!("not an object");
        };
        let canonical = canonical_json(&Value::Object(record.clone())).unwrap();
        assert_eq!(canonical.as_bytes(), bytes.as_slice(), "canonical form");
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
    records
}
