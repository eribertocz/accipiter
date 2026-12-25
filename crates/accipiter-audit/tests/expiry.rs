//! Expiry by whole UTC days over in-memory places and the test clock (AUD-9.2 to AUD-9.10; test
//! cases 15 to 18 of `reading-and-expiry.md`).

#![cfg(test)]

mod common;

use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

use accipiter_audit::{AuditReading, Expiry};
use accipiter_ports::{AuditReader, AuditTrail, ObjectKey, ObjectStore, UtcDay};
use common::raw::RawChain;
use common::reading::{Alarms, expiry_seals, publish_key, range};
use common::seals::{Places, Replica, action};
use common::{Shared, Time, block_on};
use serde_json::{Value, json};

const CHAIN: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a01";
const OTHER_CHAIN: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a09";

/// A chain with two records on each of 2026-11-25, 26 and 27, one group per day, the period keys
/// of those days, and objects of other components. The test clock is on 2026-11-28.
fn three_days(places: &Places) {
    let mut chain = RawChain::new(CHAIN);
    for day in 25..=27 {
        for second in 0..2 {
            chain.push(
                &format!("2026-11-{day}T10:00:0{second}.000000Z"),
                json!({ "kind": "system", "asked": { "action": "startup" } }),
            );
        }
    }
    chain.write_groups(&places.durable, &[2, 2, 2]);
    let mut objects = places.durable.objects.lock().unwrap();
    for name in [
        "audit-keys/2026-11-25.json",
        "audit-keys/2026-11-26.json",
        "audit-keys/2026-11-27.json",
        "models/registry.json",
        "models/active.json",
    ] {
        objects.insert(ObjectKey::new(name).unwrap(), b"{}".to_vec());
    }
}

fn expiry(
    places: &Places,
    trail: Arc<dyn AuditTrail>,
    chain_id: &str,
) -> (Expiry<Shared, Shared, Time>, Arc<Alarms>) {
    let alarms = Arc::new(Alarms::default());
    let expiry = Expiry::new(
        places.durable_store(),
        expiry_seals(places),
        Time(Arc::clone(&places.time)),
        trail,
        chain_id.to_owned(),
        NonZeroU32::new(1).unwrap(),
        Arc::clone(&alarms) as _,
    );
    (expiry, alarms)
}

fn of_replica(places: &Places, replica: &Replica) -> (Expiry<Shared, Shared, Time>, Arc<Alarms>) {
    expiry(places, Arc::clone(&replica.log) as _, &replica.chain_id())
}

fn keys(places: &Places, prefix: &str) -> Vec<String> {
    let durable = &places.durable;
    durable
        .stored()
        .into_iter()
        .chain(durable.period_keys())
        .map(|(key, _)| key.as_str().to_owned())
        .filter(|key| key.starts_with(prefix))
        .collect()
}

fn expired_records(places: &Places, chain_id: &str) -> Vec<Value> {
    places
        .chain(chain_id)
        .iter()
        .filter(|record| action(record) == Some("audit_expired"))
        .map(|record| record["asked"]["periods"].clone())
        .collect()
}

fn day(text: &str) -> UtcDay {
    UtcDay::parse(text).unwrap()
}

#[test]
fn aud_9_7_test_case_15_expired_days_are_removed_in_order_and_recorded_once() {
    let places = Places::new();
    three_days(&places);
    let replica = block_on(places.replica(7));
    let (expiry, alarms) = of_replica(&places, &replica);
    let round = block_on(expiry.check()).unwrap();
    assert_eq!(round.removed, [day("2026-11-25"), day("2026-11-26")]);
    assert_eq!(
        keys(&places, &format!("audit/{CHAIN}/")),
        [format!("audit/{CHAIN}/00000000000000000005.json")]
    );
    assert_eq!(
        keys(&places, "audit-summaries/"),
        [
            format!("audit-summaries/{CHAIN}/2026-11-25.json"),
            format!("audit-summaries/{CHAIN}/2026-11-26.json"),
        ]
    );
    assert_eq!(keys(&places, "audit-keys/"), ["audit-keys/2026-11-27.json"]);
    assert_eq!(
        expired_records(&places, &replica.chain_id()),
        [json!(["2026-11-25", "2026-11-26"])]
    );
    assert_eq!(
        keys(&places, "models/").len(),
        2,
        "AUD-9.6: the models stay"
    );
    let claim: Value = serde_json::from_slice(
        &places.durable.objects.lock().unwrap()
            [&ObjectKey::new("audit-expiry/2026-11-25.json").unwrap()],
    )
    .unwrap();
    assert_eq!(claim["done"], true);
    assert_eq!(claim["chain_id"], replica.chain_id());
    assert_eq!(alarms.reported().len(), 0);
    assert_eq!(block_on(expiry.check()).unwrap().removed, []);
    assert_eq!(expired_records(&places, &replica.chain_id()).len(), 1);
}

#[test]
fn aud_9_2_a_removed_period_loses_its_records_and_its_key() {
    let places = Places::new();
    three_days(&places);
    let replica = block_on(places.replica(7));
    let (expiry, _) = of_replica(&places, &replica);
    block_on(expiry.check()).unwrap();
    let records: Vec<String> = places
        .chain(CHAIN)
        .iter()
        .map(|record| {
            record["time"]
                .as_str()
                .unwrap()
                .get(..10)
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(records, ["2026-11-27", "2026-11-27"]);
    assert!(!keys(&places, "audit-keys/").contains(&"audit-keys/2026-11-26.json".to_owned()));
}

#[test]
fn aud_9_5_the_removal_is_one_system_record_naming_the_periods() {
    let places = Places::new();
    three_days(&places);
    let replica = block_on(places.replica(7));
    let (expiry, _) = of_replica(&places, &replica);
    block_on(expiry.check()).unwrap();
    let chain = places.chain(&replica.chain_id());
    let expired: Vec<_> = chain
        .iter()
        .filter(|record| action(record) == Some("audit_expired"))
        .collect();
    assert_eq!(expired.len(), 1);
    assert_eq!(expired[0]["kind"], "system");
    assert_eq!(
        expired[0]["asked"]["periods"],
        json!(["2026-11-25", "2026-11-26"])
    );
}

#[test]
fn aud_9_6_the_active_models_are_kept() {
    let places = Places::new();
    three_days(&places);
    let replica = block_on(places.replica(7));
    let (expiry, _) = of_replica(&places, &replica);
    block_on(expiry.check()).unwrap();
    assert_eq!(
        keys(&places, "models/"),
        ["models/active.json", "models/registry.json"]
    );
}

#[test]
fn aud_9_3_one_summary_per_chain_and_deleted_day() {
    let places = Places::new();
    three_days(&places);
    let replica = block_on(places.replica(7));
    let (expiry, _) = of_replica(&places, &replica);
    block_on(expiry.check()).unwrap();
    let summary: Value = serde_json::from_slice(
        &places.durable.objects.lock().unwrap()
            [&ObjectKey::new(&format!("audit-summaries/{CHAIN}/2026-11-25.json")).unwrap()],
    )
    .unwrap();
    assert_eq!(summary["first_seq"], 1);
    assert_eq!(summary["last_seq"], 2);
    assert_eq!(summary["last_hash"].as_str().unwrap().len(), 71);
}

#[test]
fn aud_9_10_test_case_18_verification_after_expiry_continues_the_summary() {
    let places = Places::new();
    three_days(&places);
    let replica = block_on(places.replica(7));
    let (expiry, _) = of_replica(&places, &replica);
    block_on(expiry.check()).unwrap();
    let summary: Value = serde_json::from_slice(
        &places.durable.objects.lock().unwrap()
            [&ObjectKey::new(&format!("audit-summaries/{CHAIN}/2026-11-26.json")).unwrap()],
    )
    .unwrap();
    assert_eq!(
        summary,
        json!({
            "contract": "accipiter.audit_summary",
            "chain_id": CHAIN,
            "period": "2026-11-26",
            "first_seq": 3,
            "last_seq": 4,
            "last_hash": summary["last_hash"],
            "kid": expiry_seals(&places).key.kid(),
            "signature": summary["signature"],
        })
    );
    let alarms = Arc::new(Alarms::default());
    let reading = AuditReading::new(places.durable_store(), places.seals_store(), alarms as _);
    let verification =
        block_on(reading.verify(&range("2026-11-25T00:00:00Z", "2026-11-29T00:00:00Z"))).unwrap();
    assert_eq!(verification.discrepancy, None);
    assert!(verification.open_chains.contains(&CHAIN.to_owned()));
}

#[test]
fn aud_9_8_test_case_16_one_replica_works_on_a_day() {
    let places = Places::new();
    three_days(&places);
    let first = block_on(places.replica(7));
    let second = block_on(places.replica(8));
    places.durable.objects.lock().unwrap().insert(
        ObjectKey::new("audit-expiry/2026-11-25.json").unwrap(),
        serde_json::to_vec(&json!({
            "period": "2026-11-25",
            "chain_id": OTHER_CHAIN,
            "time": "2026-11-28T11:30:00.000000Z",
        }))
        .unwrap(),
    );
    let (by_first, _) = of_replica(&places, &first);
    assert_eq!(block_on(by_first.check()).unwrap().removed, []);
    assert!(places.durable.deleted.lock().unwrap().is_empty());
    places.advance(Duration::from_secs(3_600));
    let (by_second, _) = of_replica(&places, &second);
    let removed = block_on(by_second.check()).unwrap().removed;
    assert_eq!(removed.len(), 2);
    assert_eq!(block_on(by_first.check()).unwrap().removed, []);
    let deleted = places.durable.deleted.lock().unwrap().clone();
    let mut distinct = deleted.clone();
    distinct.dedup();
    assert_eq!(deleted, distinct, "no group deleted twice");
    assert_eq!(keys(&places, "audit-summaries/").len(), 2);
    assert_eq!(expired_records(&places, &first.chain_id()).len(), 0);
    assert_eq!(expired_records(&places, &second.chain_id()).len(), 1);
}

#[test]
fn aud_9_9_test_case_17_an_interrupted_expiry_resumes_and_records_once() {
    let places = Places::new();
    three_days(&places);
    let replica = block_on(places.replica(7));
    let (expiry, alarms) = of_replica(&places, &replica);
    *places.durable.refuse_deletes.lock().unwrap() = Some("audit-keys/".to_owned());
    assert!(block_on(expiry.check()).is_err());
    assert_eq!(keys(&places, &format!("audit/{CHAIN}/")).len(), 2);
    assert_eq!(keys(&places, "audit-keys/").len(), 3);
    assert_eq!(expired_records(&places, &replica.chain_id()).len(), 0);
    assert_eq!(alarms.reported(), ["audit_expiry_failed"]);
    *places.durable.refuse_deletes.lock().unwrap() = None;
    places.advance(Duration::from_secs(3_600));
    let removed = block_on(expiry.check()).unwrap().removed;
    assert_eq!(removed, [day("2026-11-25"), day("2026-11-26")]);
    assert_eq!(keys(&places, "audit-keys/"), ["audit-keys/2026-11-27.json"]);
    assert_eq!(expired_records(&places, &replica.chain_id()).len(), 1);
    assert_eq!(
        alarms.reported(),
        ["audit_expiry_failed", "expiry_recovered"]
    );
}

#[test]
fn aud_9_4_seals_are_never_deleted() {
    let places = Places::new();
    three_days(&places);
    let replica = block_on(async {
        publish_key(&places).await;
        let replica = places.replica(7).await;
        replica.sealer.tick().await.unwrap();
        replica
    });
    let before = places.seals();
    let (expiry, _) = of_replica(&places, &replica);
    block_on(expiry.check()).unwrap();
    assert_eq!(places.seals(), before);
    assert_ne!(block_on(places.seals_store().list(None)).unwrap().len(), 0);
}
