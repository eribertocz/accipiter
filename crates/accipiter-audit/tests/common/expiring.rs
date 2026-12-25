//! Chains of three days about to expire, their seals, and the checks of an expiry over them. The
//! test clock is on 2026-11-28 and the retention is one day.

use std::num::NonZeroU32;
use std::sync::Arc;

use accipiter_audit::{Expiry, ExpirySeals, SealKey};
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{
    AuditReader, AuditTrail, DurableExpiryStore, ObjectKey, ObjectStore, UtcDay, Verification,
};
use serde_json::{Value, json};

use super::raw::RawChain;
use super::reading::{Alarms, expiry_seals, range, reader};
use super::seals::{Places, Replica, pkcs8, sha256};
use super::{Time, block_on};

pub const CHAIN: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a01";
pub const OTHER: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a09";
pub const REQUEST: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0b25";
pub const DAYS: [&str; 3] = ["2026-11-25", "2026-11-26", "2026-11-27"];

/// The chain `chain_id` with a request start record and another record on each of [`DAYS`], one
/// group for each record, and the period keys and the receipt of those requests.
pub fn chain_of_three_days(places: &Places, chain_id: &str) -> RawChain {
    let mut chain = RawChain::new(chain_id);
    for day in DAYS {
        chain.push(
            &format!("{day}T10:00:00.000000Z"),
            json!({ "kind": "request", "phase": "start", "request_id": REQUEST }),
        );
        chain.push(
            &format!("{day}T10:00:01.000000Z"),
            json!({ "kind": "system", "asked": { "action": "seal_issued" } }),
        );
    }
    chain.write_groups(&places.durable, &[1; 6]);
    for day in DAYS {
        put(places, &format!("audit-keys/{day}.json"), b"{}");
    }
    put(places, &format!("receipts/{REQUEST}"), b"receipt");
    chain
}

pub fn put(places: &Places, key: &str, bytes: &[u8]) {
    let key = ObjectKey::new(key).unwrap();
    let mut objects = places.durable.objects.lock().unwrap();
    objects.insert(key, bytes.to_vec());
}

pub fn keys(places: &Places, prefix: &str) -> Vec<String> {
    let objects = places.durable.objects.lock().unwrap();
    let names = objects.keys().map(|key| key.as_str().to_owned());
    names.filter(|key| key.starts_with(prefix)).collect()
}

pub fn summary_key(chain_id: &str, day: &str) -> ObjectKey {
    ObjectKey::new(&format!("audit-summaries/{chain_id}/{day}.json")).unwrap()
}

/// Seals `seals` numbered from 1 and signed with the key of `seed`, each `(time, chain, seq)` of
/// the records of `chains`.
pub fn write_seals(places: &Places, seed: u8, chains: &[&RawChain], seals: &[(&str, usize, u64)]) {
    let key = SealKey::from_pkcs8(&pkcs8(seed)).unwrap();
    let pair = aws_lc_rs::signature::Ed25519KeyPair::from_pkcs8(&pkcs8(seed)).unwrap();
    let mut previous = Value::Null;
    for (index, (time, chain, seq)) in seals.iter().enumerate() {
        let chain = chains[*chain];
        let record = &chain.records[usize::try_from(*seq).unwrap() - 1];
        let mut seal = json!({
            "contract": "accipiter.audit_seal",
            "contract_version": "1.0.0",
            "seal_seq": index + 1,
            "prev_seal_hash": previous,
            "time": time,
            "chains": [{ "chain_id": chain.chain_id, "seq": seq, "hash": record["hash"] }],
            "kid": key.kid(),
        });
        let signature = pair.sign(canonical_json(&seal).unwrap().as_bytes());
        seal["signature"] = json!(accipiter_contracts::base64::encode(
            signature.as_ref(),
            accipiter_contracts::base64::Encoding::StandardPadded,
        ));
        let bytes = canonical_json(&seal).unwrap().into_bytes();
        previous = json!(sha256(&bytes));
        let object = ObjectKey::new(&format!("seals/{:020}.json", index + 1)).unwrap();
        places.seals.objects.lock().unwrap().insert(object, bytes);
    }
}

pub fn expiry_over<E: DurableExpiryStore, S: ObjectStore>(
    places: &Places,
    store: E,
    seals: ExpirySeals<S>,
    trail: Arc<dyn AuditTrail>,
    chain_id: String,
) -> (Expiry<E, S, Time>, Arc<Alarms>) {
    let alarms = Arc::new(Alarms::default());
    let expiry = Expiry::new(
        store,
        seals,
        Time(Arc::clone(&places.time)),
        trail,
        chain_id,
        NonZeroU32::new(1).unwrap(),
        Arc::clone(&alarms) as _,
    );
    (expiry, alarms)
}

/// One check of the expiry of `replica`: the days it removed and the alarms it raised.
pub fn check(places: &Places, replica: &Replica) -> (Vec<String>, Vec<&'static str>) {
    let (expiry, alarms) = expiry_over(
        places,
        places.durable_store(),
        expiry_seals(places),
        Arc::clone(&replica.log) as _,
        replica.chain_id(),
    );
    let removed = block_on(expiry.check()).unwrap().removed;
    (
        removed.into_iter().map(UtcDay::text).collect(),
        alarms.reported(),
    )
}

pub fn verify(places: &Places) -> Verification {
    let (reading, _) = reader(places);
    block_on(reading.verify(&range("2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z"))).unwrap()
}
