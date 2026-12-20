//! Replicas that share a durable place, a seals place and a clock (AUD-6.1, AUD-7).

use std::fmt::Write as _;
use std::num::NonZeroU64;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accipiter_audit::{SealKey, SealSettings, Sealer, SealingMonitor};
use accipiter_ports::ObjectStore;
use aws_lc_rs::digest::{SHA256, digest};
use serde_json::{Map, Value, json};

use super::{MemoryStore, Shared, TestLog, TestTime, Time, group_records, replica_log, test_time};

pub type TestSealer<P = Shared> = Sealer<Shared, Time, Time, P>;

/// The PKCS#8 v1 DER document of the Ed25519 key of the 32-byte `seed` (RFC 8410).
pub fn pkcs8(seed: u8) -> Vec<u8> {
    let mut document = vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20,
    ];
    document.extend([seed; 32]);
    document
}

/// `sha256:` and the lower-case hexadecimal SHA-256 of `bytes`.
pub fn sha256(bytes: &[u8]) -> String {
    let mut text = String::from("sha256:");
    for byte in digest(&SHA256, bytes).as_ref() {
        write!(text, "{byte:02x}").unwrap();
    }
    text
}

/// The reports of a sealer: each delay, and how many alarms (AUD-7.4).
#[derive(Default)]
pub struct Reports {
    pub delays: Mutex<Vec<Duration>>,
    pub alarms: Mutex<usize>,
}

impl SealingMonitor for Reports {
    fn sealing_delay(&self, delay: Duration) {
        self.delays.lock().unwrap().push(delay);
    }

    fn seal_delayed(&self) {
        *self.alarms.lock().unwrap() += 1;
    }
}

/// The durable place, the seals place and the time that every replica of a test shares.
pub struct Places {
    pub durable: Arc<MemoryStore>,
    pub seals: Arc<MemoryStore>,
    pub time: Arc<TestTime>,
}

impl Places {
    pub fn new() -> Self {
        Self {
            durable: Arc::new(MemoryStore::default()),
            seals: Arc::new(MemoryStore::default()),
            time: test_time(),
        }
    }

    pub fn durable_store(&self) -> Shared {
        Shared(Arc::clone(&self.durable), Time(Arc::clone(&self.time)))
    }

    pub fn seals_store(&self) -> Shared {
        Shared(Arc::clone(&self.seals), Time(Arc::clone(&self.time)))
    }

    /// A started replica whose chain is drawn from `seed`, sealing over `seals`.
    pub async fn replica_with<P: ObjectStore>(&self, seed: u64, seals: P) -> Replica<P> {
        let log = replica_log(&self.durable, &self.time, seed);
        log.start().await.unwrap();
        let key = SealKey::from_pkcs8(&pkcs8(9)).unwrap();
        let reports = Arc::new(Reports::default());
        let monitor = Arc::clone(&reports) as Arc<dyn SealingMonitor>;
        let sealer = Sealer::new(
            Arc::clone(&log),
            seals,
            key,
            SealSettings::default(),
            monitor,
        );
        Replica {
            log,
            sealer,
            reports,
        }
    }

    pub async fn replica(&self, seed: u64) -> Replica {
        self.replica_with(seed, self.seals_store()).await
    }

    /// The stored seals, in order of their numbers.
    pub fn seals(&self) -> Vec<(String, Vec<u8>)> {
        self.seals
            .stored()
            .into_iter()
            .map(|(key, bytes)| (key.as_str().to_owned(), bytes))
            .collect()
    }

    /// The stored seal `index` (from 0) as a JSON object.
    pub fn seal(&self, index: usize) -> Map<String, Value> {
        let Value::Object(seal) = serde_json::from_slice(&self.seals()[index].1).unwrap() else {
            panic!("a seal is an object");
        };
        seal
    }

    /// Every stored record of the chain `chain_id`, in order.
    pub fn chain(&self, chain_id: &str) -> Vec<Map<String, Value>> {
        self.durable
            .stored()
            .into_iter()
            .filter(|(key, _)| key.as_str().starts_with(&format!("audit/{chain_id}/")))
            .flat_map(|(_, bytes)| group_records(&bytes))
            .collect()
    }

    pub fn advance(&self, duration: Duration) {
        self.time.advance(duration);
    }
}

pub struct Replica<P = Shared> {
    pub log: Arc<TestLog>,
    pub sealer: TestSealer<P>,
    pub reports: Arc<Reports>,
}

impl<P> Replica<P> {
    pub fn chain_id(&self) -> String {
        self.log.chain_id().to_string()
    }
}

/// The `{chain_id, seq, hash}` of the last record of `records`.
pub fn head(records: &[Map<String, Value>]) -> Value {
    let last = records.last().unwrap();
    json!({ "chain_id": last["chain_id"], "seq": last["seq"], "hash": last["hash"] })
}

pub fn action(record: &Map<String, Value>) -> Option<&str> {
    record.get("asked")?.get("action")?.as_str()
}

pub fn number(value: u64) -> NonZeroU64 {
    NonZeroU64::new(value).unwrap()
}
