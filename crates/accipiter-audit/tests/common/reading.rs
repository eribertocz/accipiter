//! What reading and expiry tests share: the alarms reported, the range of the test day, the
//! reader over the places, and ways to alter what a place holds.

use std::sync::{Arc, Mutex};

use accipiter_audit::{AuditMonitor, AuditReading, ExpirySeals, SealKey, publish_seal_key};
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{AuditRange, ObjectKey, parse_instant};
use serde_json::{Map, Value};

use super::seals::{Places, pkcs8};
use super::{MemoryStore, Shared, Time, group_records};

/// The alarms reported: integrity broken, expiry failed and expiry recovered, in order.
#[derive(Default)]
pub struct Alarms(pub Mutex<Vec<&'static str>>);

impl Alarms {
    pub fn reported(&self) -> Vec<&'static str> {
        self.0.lock().unwrap().clone()
    }
}

impl AuditMonitor for Alarms {
    fn integrity_broken(&self) {
        self.0.lock().unwrap().push("audit_integrity_broken");
    }

    fn expiry_failed(&self) {
        self.0.lock().unwrap().push("audit_expiry_failed");
    }

    fn expiry_recovered(&self) {
        self.0.lock().unwrap().push("expiry_recovered");
    }
}

/// From `from` to `to`, RFC 3339.
pub fn range(from: &str, to: &str) -> AuditRange {
    AuditRange::new(parse_instant(from).unwrap(), parse_instant(to).unwrap()).unwrap()
}

/// The UTC day of the test clock, 2026-11-28.
pub fn test_day() -> AuditRange {
    range("2026-11-28T00:00:00Z", "2026-11-29T00:00:00Z")
}

/// The reader over the places of `places`, and its alarms.
pub fn reader(places: &Places) -> (AuditReading<Shared, Shared>, Arc<Alarms>) {
    let alarms = Arc::new(Alarms::default());
    let durable = Shared(Arc::clone(&places.durable), Time(Arc::clone(&places.time)));
    let reading = AuditReading::new(durable, places.seals_store(), Arc::clone(&alarms) as _);
    (reading, alarms)
}

/// What an expiry over `places` verifies and signs with: the seal key of the test replicas.
pub fn expiry_seals(places: &Places) -> ExpirySeals<Shared> {
    ExpirySeals {
        place: places.seals_store(),
        key: SealKey::from_pkcs8(&pkcs8(9)).unwrap(),
    }
}

/// Writes the public key of the seal key of the test replicas to the seals place (AUD-8.3b).
pub async fn publish_key(places: &Places) {
    let key = SealKey::from_pkcs8(&pkcs8(9)).unwrap();
    publish_seal_key(&places.seals_store(), &key).await.unwrap();
}

/// Rewrites every group of `chain_id` in `store` with `change` applied to its records; an empty
/// group is removed.
pub fn rewrite(store: &MemoryStore, chain_id: &str, change: impl Fn(&mut Vec<Map<String, Value>>)) {
    let mut objects = store.objects.lock().unwrap();
    let keys: Vec<ObjectKey> = objects
        .keys()
        .filter(|key| key.as_str().starts_with(&format!("audit/{chain_id}/")))
        .cloned()
        .collect();
    for key in keys {
        let mut records = group_records(&objects[&key]);
        change(&mut records);
        if records.is_empty() {
            objects.remove(&key);
        } else {
            let group = Value::Array(records.into_iter().map(Value::Object).collect());
            objects.insert(key, canonical_json(&group).unwrap().into_bytes());
        }
    }
}
