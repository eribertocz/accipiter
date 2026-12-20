//! The sealed part of a record: its period keys, its encryption and its content (AUD-3.2, AUD-5).

#![cfg(test)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use accipiter_audit::{AuditError, GroupCommit, read_chain};
use accipiter_ports::ObjectKey;
use common::{
    Bench, block_on, group_records, log_over, open_sealed, period_key, recomputed_hash,
    sealed_start, start,
};
use serde_json::json;

const DAY: &str = "2026-11-28";

fn bench() -> Bench {
    common::bench(GroupCommit::new(0, 256, 2_000).unwrap())
}

/// The name `<chain_id>:<seq>` of the record `seq` of the log of `bench`.
fn name(bench: &Bench, seq: u64) -> String {
    format!("{}:{seq}", bench.log.chain_id())
}

/// Every stored record, as written, with its sealed part.
fn stored_records(bench: &Bench) -> Vec<serde_json::Map<String, serde_json::Value>> {
    bench
        .store
        .stored()
        .iter()
        .flat_map(|(_, bytes)| group_records(bytes))
        .collect()
}

#[test]
fn aud_5_2b_aud_3_2_a_request_record_seals_the_request_and_the_security_context() {
    let bench = bench();
    block_on(bench.log.record(&sealed_start(1))).unwrap();
    let records = stored_records(&bench);
    let record = &records[1];
    assert_eq!(record["sealed"]["period"], DAY);
    let members: Vec<&String> = record["sealed"].as_object().unwrap().keys().collect();
    assert_eq!(members, ["ciphertext", "nonce", "period"]);
    let key = period_key(&bench.store, DAY);
    let clear = open_sealed(&key, record, &name(&bench, 2)).unwrap();
    assert_eq!(
        clear["request"]["query"]["where"],
        "orders.zone = 'filter-value-south-4410'"
    );
    assert!(clear["request"].get("session").is_none(), "no ticket");
    assert_eq!(
        clear["security_context"],
        json!({
            "subject": "company:u-123",
            "roles": ["zone_analyst"],
            "attributes": {"zone": "attribute-value-north-7731"}
        })
    );
}

#[test]
fn aud_4_3_no_value_of_the_sealed_part_is_stored_in_clear_text() {
    let bench = bench();
    block_on(bench.log.record(&sealed_start(1))).unwrap();
    let everything: Vec<u8> = bench
        .store
        .stored()
        .into_iter()
        .chain(bench.store.period_keys())
        .flat_map(|(_, bytes)| bytes)
        .collect();
    let text = String::from_utf8(everything).unwrap();
    for value in [
        "filter-value-south-4410",
        "attribute-value-north-7731",
        "ticket-value-never-stored",
    ] {
        assert!(!text.contains(value), "{value}");
    }
}

#[test]
fn aud_5_2b_a_sealed_part_copied_into_the_next_record_does_not_decrypt() {
    let bench = bench();
    for number in 1..=6 {
        block_on(bench.log.record(&sealed_start(number))).unwrap();
    }
    let records = stored_records(&bench);
    let key = period_key(&bench.store, DAY);
    assert!(open_sealed(&key, &records[4], &name(&bench, 5)).is_some());
    let mut sixth = records[5].clone();
    sixth.insert("sealed".to_owned(), records[4]["sealed"].clone());
    assert_eq!(open_sealed(&key, &sixth, &name(&bench, 6)), None);
}

#[test]
fn aud_5_4_the_hash_covers_the_ciphertext() {
    let bench = bench();
    block_on(bench.log.record(&sealed_start(1))).unwrap();
    let record = stored_records(&bench).remove(1);
    assert_eq!(record["hash"], recomputed_hash(&record).as_str());
    let mut altered = record.clone();
    altered["sealed"]["ciphertext"] = json!("AAAA");
    assert_ne!(altered["hash"], recomputed_hash(&altered).as_str());
}

#[test]
fn aud_5_2a_two_replicas_writing_the_first_record_of_a_day_share_one_period_key() {
    let bench = bench();
    let settings = GroupCommit::new(0, 256, 2_000).unwrap();
    let other = Arc::new(log_over(&bench.store, &bench.time, 11, settings));
    block_on(async {
        let first_log = Arc::clone(&bench.log);
        let second_log = Arc::clone(&other);
        let first = tokio::spawn(async move { first_log.record(&sealed_start(1)).await });
        let second = tokio::spawn(async move { second_log.record(&sealed_start(2)).await });
        first.await.unwrap().unwrap();
        second.await.unwrap().unwrap();
    });
    assert_eq!(bench.store.period_keys().len(), 1, "one key for the day");
    let key = period_key(&bench.store, DAY);
    for chain_id in [bench.log.chain_id(), other.chain_id()] {
        let prefix = ObjectKey::new(&format!("audit/{chain_id}")).unwrap();
        let records: Vec<_> = bench
            .store
            .stored()
            .into_iter()
            .filter(|(key, _)| key.is_under(&prefix))
            .flat_map(|(_, bytes)| group_records(&bytes))
            .collect();
        let sealed = records.last().unwrap();
        let seq = sealed["seq"].as_u64().unwrap();
        let name = format!("{chain_id}:{seq}");
        assert!(open_sealed(&key, sealed, &name).is_some(), "{name}");
    }
}

#[test]
fn aud_5_1_each_utc_day_has_its_own_period_key() {
    let bench = bench();
    block_on(bench.log.record(&sealed_start(1))).unwrap();
    bench.time.advance(Duration::from_hours(24));
    block_on(bench.log.record(&sealed_start(2))).unwrap();
    let keys: Vec<String> = bench
        .store
        .period_keys()
        .iter()
        .map(|(key, _)| key.as_str().to_owned())
        .collect();
    assert_eq!(
        keys,
        ["audit-keys/2026-11-28.json", "audit-keys/2026-11-29.json"]
    );
    let records = stored_records(&bench);
    assert_eq!(records[2]["sealed"]["period"], "2026-11-29");
    let key = period_key(&bench.store, "2026-11-29");
    assert!(open_sealed(&key, &records[2], &name(&bench, 3)).is_some());
    assert_ne!(key, period_key(&bench.store, DAY));
}

#[test]
fn aud_5_2b_a_record_with_nothing_to_seal_has_no_sealed_member_and_draws_no_key() {
    let bench = bench();
    block_on(bench.log.record(&start(1))).unwrap();
    assert!(
        stored_records(&bench)
            .iter()
            .all(|record| !record.contains_key("sealed"))
    );
    assert_eq!(bench.store.period_keys(), []);
}

#[test]
fn aud_5_2a_a_period_key_that_does_not_unwrap_fails_like_an_unavailable_store() {
    let bench = bench();
    block_on(bench.log.start()).unwrap();
    let other_master = json!({"period": DAY, "nonce": "AAAAAAAAAAAAAAAA", "wrapped": "AAAA"});
    let key = ObjectKey::new(&format!("audit-keys/{DAY}.json")).unwrap();
    bench
        .store
        .objects
        .lock()
        .unwrap()
        .insert(key, other_master.to_string().into_bytes());
    let answer = block_on(bench.log.record(&sealed_start(1)));
    assert_eq!(answer, Err(AuditError::Unavailable));
    assert!(!bench.log.is_ready());
    assert_eq!(stored_records(&bench).len(), 1, "only the start-up record");
}

#[test]
fn aud_5_3_reading_a_chain_does_not_return_the_sealed_part() {
    let bench = bench();
    block_on(bench.log.record(&sealed_start(1))).unwrap();
    assert!(stored_records(&bench)[1].contains_key("sealed"));
    let read = block_on(read_chain(
        &common::Shared(
            Arc::clone(&bench.store),
            common::Time(Arc::clone(&bench.time)),
        ),
        bench.log.chain_id(),
    ))
    .unwrap();
    assert_eq!(read.len(), 2);
    assert!(read.iter().all(|record| !record.contains_key("sealed")));
}

#[test]
fn aud_4_4_reading_decrypts_nothing() {
    let bench = bench();
    block_on(bench.log.record(&sealed_start(1))).unwrap();
    let mut stored = stored_records(&bench);
    let read = block_on(read_chain(
        &common::Shared(
            Arc::clone(&bench.store),
            common::Time(Arc::clone(&bench.time)),
        ),
        bench.log.chain_id(),
    ))
    .unwrap();
    stored[1].remove("sealed");
    assert_eq!(read, stored, "the clear-text part only, as written");
}

#[test]
fn aud_5_2_a_period_key_is_stored_only_wrapped_with_the_master_key() {
    let bench = bench();
    block_on(bench.log.record(&sealed_start(1))).unwrap();
    let key = period_key(&bench.store, DAY);
    assert_eq!(key.len(), 32);
    let (_, bytes) = bench.store.period_keys().remove(0);
    let document: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let wrapped = common::base64_decode(document["wrapped"].as_str().unwrap());
    assert_eq!(wrapped.len(), 48, "the key and its tag");
    assert!(!bytes.windows(32).any(|window| window == key.as_slice()));
    assert!(!wrapped.windows(32).any(|window| window == key.as_slice()));
}
