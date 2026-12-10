//! What the ticket tests share: stores in memory, keys from fixed seeds, a test clock and the
//! replicas built on them. Every key and value is invented (TST-3.5).

#![allow(dead_code, reason = "each test file uses part of the helpers")]

pub mod world;

use std::collections::{BTreeMap, BTreeSet};
use std::future::{Future, ready};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accipiter_contracts::canonical::canonical_json;
use accipiter_contracts::{SessionTicket, Timestamp};
use accipiter_ports::{
    ConditionalWrite, IssuerId, ObjectEntry, ObjectKey, ObjectStore, SeededRandomness, StoreError,
    StoredObject, Subject, TestClock, UtcTimestamp, Version, WorkStore,
};
use accipiter_session::{
    SessionDescription, SessionKind, SessionTickets, TicketKey, TicketSettings,
};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use serde_json::Value;

/// 2026-11-28T12:00:00Z, in seconds.
pub const START: i64 = 1_795_867_200;

/// Eight hours, the default duration of a session.
pub const EIGHT_HOURS: i64 = 28_800;

/// `max_duration_seconds` of the tests.
pub const MAX_DURATION: u32 = 86_400;

/// A store in memory, whose operations can be made to fail.
#[derive(Default)]
pub struct MemoryStore {
    objects: Mutex<BTreeMap<ObjectKey, Vec<u8>>>,
    pub lists_fail: AtomicBool,
    pub reads_fail: AtomicBool,
    pub writes_fail: AtomicBool,
    pub deletes_fail: AtomicBool,
    unreadable: Mutex<BTreeSet<String>>,
    pub deleted: Mutex<Vec<String>>,
}

fn failing(flag: &AtomicBool) -> Result<(), StoreError> {
    if flag.load(Ordering::SeqCst) {
        Err(StoreError::Unavailable)
    } else {
        Ok(())
    }
}

impl MemoryStore {
    pub fn put(&self, key: &str, bytes: &[u8]) {
        let key = ObjectKey::new(key).unwrap();
        self.objects.lock().unwrap().insert(key, bytes.to_vec());
    }

    pub fn object(&self, key: &str) -> Option<Vec<u8>> {
        let key = ObjectKey::new(key).unwrap();
        self.objects.lock().unwrap().get(&key).cloned()
    }

    pub fn keys(&self) -> Vec<String> {
        let objects = self.objects.lock().unwrap();
        objects.keys().map(|key| key.as_str().to_owned()).collect()
    }

    pub fn make_unreadable(&self, key: &str) {
        self.unreadable.lock().unwrap().insert(key.to_owned());
    }

    pub fn set(flag: &AtomicBool, value: bool) {
        flag.store(value, Ordering::SeqCst);
    }
}

/// A store shared between replicas and the test.
#[derive(Clone, Default)]
pub struct Shared(pub Arc<MemoryStore>);

impl ObjectStore for Shared {
    fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        let written = failing(&self.0.writes_fail).map(|()| {
            let mut objects = self.0.objects.lock().unwrap();
            if objects.contains_key(key) {
                return ConditionalWrite::Rejected;
            }
            objects.insert(key.clone(), bytes);
            ConditionalWrite::Written(Version::new(None, None))
        });
        ready(written)
    }

    fn update(
        &self,
        _key: &ObjectKey,
        _bytes: Vec<u8>,
        _expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        ready(Err(StoreError::Unavailable))
    }

    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<StoredObject>, StoreError>> + Send {
        let unreadable = self.0.unreadable.lock().unwrap().contains(key.as_str());
        let found = failing(&self.0.reads_fail)
            .and_then(|()| failing(&AtomicBool::new(unreadable)))
            .map(|()| {
                let objects = self.0.objects.lock().unwrap();
                objects.get(key).map(|bytes| StoredObject {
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
        let listed = failing(&self.0.lists_fail).map(|()| {
            let objects = self.0.objects.lock().unwrap();
            objects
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

impl WorkStore for Shared {
    fn delete(&self, key: &ObjectKey) -> impl Future<Output = Result<(), StoreError>> + Send {
        let deleted = failing(&self.0.deletes_fail).map(|()| {
            self.0.objects.lock().unwrap().remove(key);
            self.0.deleted.lock().unwrap().push(key.as_str().to_owned());
        });
        ready(deleted)
    }
}

/// The PKCS#8 v1 DER document of the Ed25519 key of the 32-byte `seed` (RFC 8410).
pub fn pkcs8(seed: u8) -> Vec<u8> {
    let mut document = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    document.extend([seed; 32]);
    document
}

pub fn key(seed: u8) -> TicketKey {
    TicketKey::from_pkcs8(&pkcs8(seed)).unwrap()
}

pub fn pair(seed: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_pkcs8(&pkcs8(seed)).unwrap()
}

pub fn settings(environment: &str) -> TicketSettings {
    TicketSettings {
        resource: "https://accipiter.company.example".to_owned(),
        environment: environment.to_owned(),
        max_duration_seconds: MAX_DURATION,
        closed_sessions_poll: Duration::from_secs(5),
    }
}

pub fn clock() -> Arc<TestClock> {
    Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(
        i128::from(START) * 1_000_000_000,
    )))
}

pub type Replica = SessionTickets<Shared, Shared>;

/// A replica that signs with the key of `seed`, in the environment `prod`.
pub async fn replica(durable: &Shared, work: &Shared, clock: &Arc<TestClock>, seed: u8) -> Replica {
    replica_in("prod", durable, work, clock, seed).await
}

pub async fn replica_in(
    environment: &str,
    durable: &Shared,
    work: &Shared,
    clock: &Arc<TestClock>,
    seed: u8,
) -> Replica {
    SessionTickets::start(
        key(seed),
        settings(environment),
        durable.clone(),
        work.clone(),
        clock.clone(),
        Arc::new(SeededRandomness::new(u64::from(seed))),
    )
    .await
    .unwrap()
}

pub fn issuer(text: &str) -> IssuerId {
    IssuerId::new(text.to_owned()).unwrap()
}

pub fn subject(text: &str) -> Subject {
    Subject::new(text.to_owned()).unwrap()
}

/// A current session of `issuer_id` and `subject`, issued at `issued_at` for eight hours.
pub fn description_of(issuer_id: &str, owner: &str, issued_at: i64) -> SessionDescription {
    SessionDescription {
        issuer_id: issuer(issuer_id),
        subject: subject(owner),
        model: "mh-4f2a".to_owned(),
        manifest: "m-2026-11-28-01".to_owned(),
        reference_time: Timestamp::try_from("2026-11-28T08:00:00.000000-04:00".to_owned()).unwrap(),
        time_zone: "America/La_Paz".to_owned(),
        kind: SessionKind::Current,
        issued_at,
        expires_at: issued_at + EIGHT_HOURS,
        expiry_shortened: false,
    }
}

pub fn description(issued_at: i64) -> SessionDescription {
    description_of("corporate", "u-1842", issued_at)
}

/// Base64url without padding.
pub fn encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let value = chunk
            .iter()
            .enumerate()
            .fold(0_u32, |total, (index, byte)| {
                total | u32::from(*byte) << (16 - 8 * index)
            });
        for index in 0..=chunk.len() {
            text.push(char::from(
                ALPHABET[((value >> (18 - 6 * index)) & 0x3f) as usize],
            ));
        }
    }
    text
}

/// Decodes base64url without padding.
pub fn decode(text: &str) -> Vec<u8> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut bits = 0_u32;
    let mut count = 0;
    let mut bytes = Vec::new();
    for symbol in text.bytes() {
        let value = ALPHABET.iter().position(|item| *item == symbol).unwrap();
        bits = (bits << 6) | u32::try_from(value).unwrap();
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push(u8::try_from((bits >> count) & 0xff).unwrap());
        }
    }
    bytes
}

/// The three parts of `ticket`, the first two decoded as JSON.
pub fn parts(ticket: &SessionTicket) -> (Value, Value, String) {
    let parts: Vec<&str> = ticket.as_str().split('.').collect();
    assert_eq!(parts.len(), 3);
    (
        serde_json::from_slice(&decode(parts[0])).unwrap(),
        serde_json::from_slice(&decode(parts[1])).unwrap(),
        parts[2].to_owned(),
    )
}

/// A ticket of `header` and `payload`, in canonical JSON, signed by the key of `seed`.
pub fn forge(header: &Value, payload: &Value, seed: u8) -> SessionTicket {
    let input = format!(
        "{}.{}",
        encode(canonical_json(header).unwrap().as_bytes()),
        encode(canonical_json(payload).unwrap().as_bytes())
    );
    let signature = encode(pair(seed).sign(input.as_bytes()).as_ref());
    SessionTicket::try_from(format!("{input}.{signature}")).unwrap()
}

/// The `kid` of the key of `seed`.
pub fn kid_of(seed: u8) -> String {
    key(seed).kid().to_owned()
}

/// The `x` of the key of `seed`.
pub fn x_of(seed: u8) -> String {
    encode(pair(seed).public_key().as_ref())
}

pub fn advance(clock: &TestClock, seconds: u64) {
    clock.advance(Duration::from_secs(seconds));
}
