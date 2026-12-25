//! The kept receipts deleted by the expiry of the audit log (RCP-5.1, RCP-5.1a; test case 24 of
//! `levels-and-functions.md`), over in-memory places and the test clock.

#![cfg(test)]

mod common;

use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use accipiter_audit::Expiry;
use accipiter_ports::ObjectKey;
use common::raw::RawChain;
use common::reading::{Alarms, expiry_seals};
use common::seals::Places;
use common::{Time, block_on};
use serde_json::json;

const CHAIN: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a01";
const ON_25: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0b25";
const ON_26: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0b26";
const ON_27: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0b27";

fn start(request_id: &str) -> serde_json::Value {
    json!({ "kind": "request", "phase": "start", "request_id": request_id })
}

/// A chain whose first group holds the start and end records of a request of 2026-11-25, and
/// whose second group holds the start records of a request of 2026-11-26 and of 2026-11-27, so
/// that it goes with 2026-11-27; the receipts of the three requests, the period keys and an
/// object of another component. The test clock is on 2026-11-28 and the retention is one day.
fn places() -> Places {
    let places = Places::new();
    let mut chain = RawChain::new(CHAIN);
    chain.push("2026-11-25T10:00:00.000000Z", start(ON_25));
    chain.push(
        "2026-11-25T10:00:01.000000Z",
        json!({ "kind": "request", "phase": "end", "request_id": ON_25 }),
    );
    chain.push("2026-11-26T10:00:00.000000Z", start(ON_26));
    chain.push("2026-11-27T10:00:00.000000Z", start(ON_27));
    chain.write_groups(&places.durable, &[2, 2]);
    let mut objects = places.durable.objects.lock().unwrap();
    for name in [
        "audit-keys/2026-11-25.json".to_owned(),
        "audit-keys/2026-11-26.json".to_owned(),
        "audit-keys/2026-11-27.json".to_owned(),
        format!("receipts/{ON_25}"),
        format!("receipts/{ON_26}"),
        format!("receipts/{ON_27}"),
        "models/registry.json".to_owned(),
    ] {
        objects.insert(ObjectKey::new(&name).unwrap(), b"{}".to_vec());
    }
    drop(objects);
    places
}

fn expiry(
    places: &Places,
    chain_id: &str,
    log: Arc<dyn accipiter_ports::AuditTrail>,
) -> Expiry<common::Shared, common::Shared, Time> {
    Expiry::new(
        places.durable_store(),
        expiry_seals(places),
        Time(Arc::clone(&places.time)),
        log,
        chain_id.to_owned(),
        NonZeroU32::new(1).unwrap(),
        Arc::new(Alarms::default()) as _,
    )
}

fn receipts(places: &Places) -> Vec<String> {
    let objects = places.durable.objects.lock().unwrap();
    objects
        .keys()
        .map(|key| key.as_str().to_owned())
        .filter(|key| key.starts_with("receipts/"))
        .collect()
}

fn position(places: &Places, key: &str) -> usize {
    let deleted = places.durable.deleted.lock().unwrap();
    deleted
        .iter()
        .position(|deleted| deleted.as_str() == key)
        .unwrap_or_else(|| panic!("{key} is deleted"))
}

#[test]
fn rcp_5_1a_test_case_24_the_receipts_of_the_start_records_of_an_expired_day_are_deleted() {
    let places = places();
    let replica = block_on(places.replica(7));
    let expiry = expiry(&places, &replica.chain_id(), Arc::clone(&replica.log) as _);
    block_on(expiry.check()).unwrap();
    assert_eq!(receipts(&places), [format!("receipts/{ON_27}")]);
    let first_group = format!("audit/{CHAIN}/00000000000000000001.json");
    assert!(
        position(&places, &format!("receipts/{ON_25}")) < position(&places, &first_group),
        "RCP-5.1a: the receipt goes before the records"
    );
    let objects = places.durable.objects.lock().unwrap();
    assert!(objects.contains_key(&ObjectKey::new("models/registry.json").unwrap()));
}

#[test]
fn rcp_5_1a_a_receipt_already_gone_is_not_an_error_and_an_interrupted_expiry_finishes_the_deletes()
{
    let places = places();
    places
        .durable
        .objects
        .lock()
        .unwrap()
        .remove(&ObjectKey::new(&format!("receipts/{ON_25}")).unwrap());
    let replica = block_on(places.replica(7));
    let expiry = expiry(&places, &replica.chain_id(), Arc::clone(&replica.log) as _);
    *places.durable.refuse_deletes.lock().unwrap() = Some(format!("receipts/{ON_26}"));
    assert!(block_on(expiry.check()).is_err());
    assert_eq!(
        receipts(&places),
        [format!("receipts/{ON_26}"), format!("receipts/{ON_27}")]
    );
    *places.durable.refuse_deletes.lock().unwrap() = None;
    places.advance(Duration::from_secs(3_600));
    assert_eq!(block_on(expiry.check()).unwrap().removed.len(), 2);
    assert_eq!(receipts(&places), [format!("receipts/{ON_27}")]);
}

#[test]
fn rcp_5_1a_aud_9_9a_a_chain_that_does_not_verify_keeps_its_receipts() {
    let places = Places::new();
    let mut chain = RawChain::new(CHAIN);
    chain.push("2026-11-25T10:00:00.000000Z", start(ON_25));
    chain.push("2026-11-27T10:00:00.000000Z", start(ON_26));
    chain.push("2026-11-27T10:00:01.000000Z", start(ON_27));
    chain.records[1].insert("time".to_owned(), json!("2026-11-25T10:00:01.000000Z"));
    chain.write_groups(&places.durable, &[1, 2]);
    let kept = [ON_25, ON_26, ON_27].map(|request| format!("receipts/{request}"));
    for key in &kept {
        let key = ObjectKey::new(key).unwrap();
        let mut objects = places.durable.objects.lock().unwrap();
        objects.insert(key, b"{}".to_vec());
    }
    let replica = block_on(places.replica(7));
    let alarms = Arc::new(Alarms::default());
    let expiry = Expiry::new(
        places.durable_store(),
        expiry_seals(&places),
        Time(Arc::clone(&places.time)),
        Arc::clone(&replica.log) as _,
        replica.chain_id(),
        NonZeroU32::new(1).unwrap(),
        Arc::clone(&alarms) as _,
    );
    assert_eq!(block_on(expiry.check()).unwrap().removed, []);
    assert!(alarms.reported().contains(&"audit_integrity_broken"));
    assert_eq!(receipts(&places), kept);
    assert_eq!(places.chain(CHAIN), chain.records);
}
