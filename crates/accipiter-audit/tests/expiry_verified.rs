//! The expiry that verifies before it deletes, and the signed summaries it leaves (AUD-7.2,
//! AUD-9.3a, AUD-9.9a, AUD-9.10; test cases 22 to 24 of `reading-and-expiry.md`), over in-memory
//! places and the test clock, which is on 2026-11-28.

#![cfg(test)]

mod common;

use std::num::NonZeroU32;
use std::sync::Arc;

use accipiter_audit::{Expiry, ExpirySeals, SealKey, SealKeySet, publish_seal_key, verify_places};
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{AuditReader, Discrepancy, DiscrepancyKind, ObjectKey};
use common::expiring::{
    CHAIN, DAYS, OTHER, chain_of_three_days, check, expiry_over, keys, put, summary_key, verify,
    write_seals,
};
use common::raw::RawChain;
use common::reading::{Alarms, expiry_seals, publish_key, range, reader, rewrite};
use common::seals::{Places, Replica, action, pkcs8, sha256};
use common::{Time, block_on, start};
use serde_json::{Map, Value, json};

fn broken_summary(chain_id: &str, seq: u64) -> Discrepancy {
    Discrepancy::Record {
        kind: DiscrepancyKind::SummarySignature,
        chain_id: chain_id.to_owned(),
        seq,
    }
}

/// Everything of `chain_id` is as it was: its six groups and its receipt, and no summary.
fn assert_whole(places: &Places, chain_id: &str) {
    assert_eq!(keys(places, &format!("audit/{chain_id}/")).len(), 6);
    assert_eq!(
        keys(places, &format!("audit-summaries/{chain_id}/")).len(),
        0
    );
}

/// An expired chain, and what its summary of 2026-11-26 holds.
fn expired() -> (Places, Replica, Value) {
    let places = Places::new();
    chain_of_three_days(&places, CHAIN);
    let replica = block_on(places.replica(7));
    assert_eq!(check(&places, &replica).0, DAYS[..2]);
    assert_eq!(verify(&places).discrepancy, None);
    let bytes = places.durable.objects.lock().unwrap()[&summary_key(CHAIN, "2026-11-26")].clone();
    let summary = serde_json::from_slice(&bytes).unwrap();
    (places, replica, summary)
}

#[test]
fn aud_9_3a_test_case_22_a_summary_that_is_not_valid_is_found_before_everything_else() {
    let (places, _replica, summary) = expired();
    let altered = |change: &dyn Fn(&mut Value)| {
        let mut summary = summary.clone();
        change(&mut summary);
        canonical_json(&summary).unwrap().into_bytes()
    };
    let unsigned = altered(&|summary| {
        for member in ["contract", "kid", "signature"] {
            summary.as_object_mut().unwrap().remove(member);
        }
    });
    let spaced = [canonical_json(&summary).unwrap().as_bytes(), b" "].concat();
    for (bytes, seq) in [
        (unsigned, 4),
        (altered(&|summary| summary["last_seq"] = json!(5)), 5),
        (altered(&|summary| summary["first_seq"] = json!(2)), 4),
        (
            altered(&|summary| summary["period"] = json!("2026-11-25")),
            4,
        ),
        (altered(&|summary| summary["chain_id"] = json!(OTHER)), 4),
        (altered(&|summary| summary["more"] = json!(1)), 4),
        (spaced, 4),
        (b"{".to_vec(), 0),
        (Vec::new(), 0),
    ] {
        put(&places, summary_key(CHAIN, "2026-11-26").as_str(), &bytes);
        let text = String::from_utf8_lossy(&bytes).into_owned();
        assert_eq!(
            verify(&places).discrepancy,
            Some(broken_summary(CHAIN, seq)),
            "{text}"
        );
    }
    rewrite(&places.durable, CHAIN, |records| {
        for record in records {
            record.insert("door".to_owned(), json!("mcp"));
        }
    });
    assert_eq!(verify(&places).discrepancy, Some(broken_summary(CHAIN, 0)));
}

#[test]
fn aud_9_3a_test_case_22_every_object_of_the_place_counts_whatever_its_name_and_the_range() {
    let (places, _replica, summary) = expired();
    let valid = canonical_json(&summary).unwrap().into_bytes();
    let other_name = format!("audit-summaries/{CHAIN}/2026-11-26.json.part");
    put(&places, &other_name, &valid);
    let (reading, _) = reader(&places);
    let later = range("2026-12-01T00:00:00Z", "2026-12-02T00:00:00Z");
    let verification = block_on(reading.verify(&later)).unwrap();
    assert_eq!(verification.discrepancy, Some(broken_summary(CHAIN, 4)));
}

#[test]
fn aud_9_3a_test_case_22_a_summary_of_a_key_that_is_not_trusted_is_not_valid() {
    let (places, _replica, _) = expired();
    let every_day = range("2026-11-01T00:00:00Z", "2026-12-01T00:00:00Z");
    let (durable, seals) = (places.durable_store(), places.seals_store());
    let own = SealKey::from_pkcs8(&pkcs8(9)).unwrap();
    let other = SealKey::from_pkcs8(&pkcs8(3)).unwrap();
    for (key, expected) in [(&own, None), (&other, Some(broken_summary(CHAIN, 2)))] {
        let trusted = SealKeySet::default().with_key_of(key);
        let found = block_on(verify_places(&durable, &seals, &trusted, &every_day)).unwrap();
        assert_eq!(found.discrepancy, expected);
    }
}

#[test]
fn aud_9_9a_test_case_23_a_chain_that_does_not_verify_is_left_whole_and_the_others_expire() {
    let places = Places::new();
    chain_of_three_days(&places, CHAIN);
    chain_of_three_days(&places, OTHER);
    rewrite(&places.durable, CHAIN, |records| {
        for record in records.iter_mut().filter(|record| record["seq"] == 2) {
            record.insert("door".to_owned(), json!("mcp"));
        }
    });
    let replica = block_on(places.replica(7));
    let (removed, alarms) = check(&places, &replica);
    assert_eq!(removed, Vec::<String>::new());
    assert_eq!(alarms.first(), Some(&"audit_integrity_broken"));
    assert_eq!(
        alarms
            .iter()
            .filter(|alarm| **alarm == "audit_integrity_broken")
            .count(),
        1
    );
    assert_whole(&places, CHAIN);
    assert_eq!(keys(&places, &format!("audit/{OTHER}/")).len(), 2);
    assert_eq!(keys(&places, &format!("audit-summaries/{OTHER}/")).len(), 2);
    assert_eq!(keys(&places, "audit-keys/").len(), 3);
    let claim = ObjectKey::new("audit-expiry/2026-11-25.json").unwrap();
    let claim = places.durable.objects.lock().unwrap()[&claim].clone();
    let claim: Value = serde_json::from_slice(&claim).unwrap();
    assert_eq!(claim.get("done"), None);
    assert!(
        places
            .chain(&replica.chain_id())
            .iter()
            .all(|record| action(record) != Some("audit_expired"))
    );
}

#[test]
fn aud_9_9a_a_chain_with_only_objects_of_0_4_0_is_left_whole_and_the_others_expire() {
    let places = Places::new();
    let old = chain_of_three_days(&places, CHAIN);
    for index in 0..old.records.len() {
        old.write_outside_an_array(&places.durable, index);
    }
    chain_of_three_days(&places, OTHER);
    let replica = block_on(places.replica(7));
    let (removed, alarms) = check(&places, &replica);
    assert_eq!(removed, Vec::<String>::new());
    assert!(alarms.contains(&"audit_integrity_broken"));
    assert_whole(&places, CHAIN);
    assert_eq!(keys(&places, &format!("audit/{OTHER}/")).len(), 2);
    assert_eq!(keys(&places, "audit-keys/").len(), 3);
    let claim = ObjectKey::new("audit-expiry/2026-11-25.json").unwrap();
    let claim = places.durable.objects.lock().unwrap()[&claim].clone();
    let claim: Value = serde_json::from_slice(&claim).unwrap();
    assert_eq!(claim.get("done"), None);
}

#[test]
fn aud_9_9a_the_day_ends_once_its_chain_verifies_again() {
    let places = Places::new();
    let chain = chain_of_three_days(&places, CHAIN);
    chain_of_three_days(&places, OTHER);
    rewrite(&places.durable, CHAIN, |records| {
        records.retain(|record| record["seq"] != 1);
    });
    let replica = block_on(places.replica(7));
    assert_eq!(check(&places, &replica).0.len(), 0);
    chain.write_groups(&places.durable, &[1; 6]);
    let (removed, alarms) = check(&places, &replica);
    assert_eq!(removed, DAYS[..2]);
    assert_eq!(alarms, Vec::<&str>::new());
    assert_eq!(keys(&places, "audit-summaries/").len(), 4);
    assert_eq!(verify(&places).discrepancy, None);
}

/// What the check of a day finds in the one chain of a place that `break_it` changed.
fn left_whole(what: &str, break_it: impl Fn(&Places, &RawChain)) {
    let places = Places::new();
    let chain = chain_of_three_days(&places, CHAIN);
    block_on(publish_key(&places));
    break_it(&places, &chain);
    let before = places.durable.objects.lock().unwrap().clone();
    let replica = block_on(places.replica(7));
    let (removed, alarms) = check(&places, &replica);
    assert_eq!(removed, Vec::<String>::new(), "{what}");
    assert!(alarms.contains(&"audit_integrity_broken"), "{what}");
    assert!(places.durable.deleted.lock().unwrap().is_empty(), "{what}");
    let after = places.durable.objects.lock().unwrap();
    for (key, bytes) in &before {
        assert_eq!(after.get(key), Some(bytes), "{what}: {key}");
    }
}

fn group(seq: u64) -> String {
    format!("audit/{CHAIN}/{seq:020}.json")
}

fn altered_group(places: &Places, chain: &RawChain, seq: u64, member: &str, value: Value) {
    let mut record = chain.records[usize::try_from(seq).unwrap() - 1].clone();
    record.insert(member.to_owned(), value);
    record.insert("hash".to_owned(), json!(common::recomputed_hash(&record)));
    let bytes = canonical_json(&json!([record])).unwrap();
    put(places, &group(seq), bytes.as_bytes());
}

#[test]
fn aud_9_9a_each_check_of_the_records_keeps_the_chain() {
    left_whole("an unreadable first group", |places, _| {
        put(places, &group(1), b"{");
    });
    left_whole("an unreadable last group to delete", |places, _| {
        put(places, &group(2), b"{");
    });
    left_whole("a gap", |places, _| {
        let key = ObjectKey::new(&group(2)).unwrap();
        places.durable.objects.lock().unwrap().remove(&key);
    });
    left_whole("a time moved to a later day", |places, chain| {
        altered_group(
            places,
            chain,
            1,
            "time",
            json!("2026-11-27T10:00:00.000000Z"),
        );
    });
    left_whole("a rewritten end", |places, chain| {
        altered_group(places, chain, 2, "door", json!("mcp"));
    });
}

#[test]
fn aud_9_9a_the_first_record_kept_must_carry_the_hash_of_the_last_one_to_delete() {
    let places = Places::new();
    let chain = chain_of_three_days(&places, CHAIN);
    altered_group(&places, &chain, 5, "prev_hash", json!(sha256(b"other")));
    let replica = block_on(places.replica(7));
    let (removed, alarms) = check(&places, &replica);
    assert_eq!(removed, ["2026-11-25"], "the first day is continued well");
    assert!(alarms.contains(&"audit_integrity_broken"));
    assert_eq!(keys(&places, &format!("audit/{CHAIN}/")).len(), 4);
}

#[test]
fn aud_9_9a_each_seal_of_a_record_to_delete_is_checked_with_its_signature() {
    left_whole("a chain rewritten whole", |places, chain| {
        write_seals(
            places,
            9,
            &[chain],
            &[("2026-11-25T10:01:00.000000Z", 0, 2)],
        );
        let mut rewritten = RawChain::new(CHAIN);
        for record in &chain.records {
            rewritten.push(record["time"].as_str().unwrap(), json!({ "kind": "other" }));
        }
        rewritten.write_groups(&places.durable, &[1; 6]);
    });
    left_whole("a seal of an unknown key", |places, chain| {
        write_seals(
            places,
            3,
            &[chain],
            &[("2026-11-25T10:01:00.000000Z", 0, 2)],
        );
    });
    left_whole("a seal older than the records", |places, chain| {
        let mut other = RawChain::new(CHAIN);
        for _ in 0..2 {
            other.push("2026-11-24T10:00:00.000000Z", json!({ "kind": "other" }));
        }
        assert_eq!(other.chain_id, chain.chain_id);
        write_seals(
            places,
            9,
            &[&other],
            &[("2026-11-24T10:01:00.000000Z", 0, 2)],
        );
    });
    left_whole("a seal that does not read", |places, _| {
        let object = ObjectKey::new("seals/00000000000000000001.json").unwrap();
        let mut seals = places.seals.objects.lock().unwrap();
        seals.insert(object, b"{".to_vec());
    });
}

#[test]
fn aud_9_9a_test_case_23_the_chain_must_hold_the_record_of_its_next_seal() {
    // The only seal names the last record, which is kept.
    let next_seal = [("2026-11-27T10:01:00.000000Z", 0, 6)];
    left_whole("a sealed record that is not there", |places, chain| {
        write_seals(places, 9, &[chain], &next_seal);
        let key = ObjectKey::new(&group(6)).unwrap();
        places.durable.objects.lock().unwrap().remove(&key);
    });
    left_whole("a sealed record with another hash", |places, chain| {
        write_seals(places, 9, &[chain], &next_seal);
        altered_group(places, chain, 6, "door", json!("mcp"));
    });
    left_whole("a kept record before the sealed one", |places, chain| {
        write_seals(places, 9, &[chain], &next_seal);
        altered_group(places, chain, 5, "door", json!("mcp"));
    });
    left_whole("a next seal of an unknown key", |places, chain| {
        write_seals(places, 3, &[chain], &next_seal);
    });
    let places = Places::new();
    let chain = chain_of_three_days(&places, CHAIN);
    write_seals(&places, 9, &[&chain], &next_seal);
    block_on(publish_key(&places));
    let replica = block_on(places.replica(7));
    let (removed, alarms) = check(&places, &replica);
    assert_eq!(removed, DAYS[..2]);
    assert_eq!(alarms, Vec::<&str>::new());
}

#[test]
fn aud_9_9a_test_case_23_the_seals_of_the_group_that_loses_receipts_are_checked() {
    let chain_of = |kind: &str| {
        let mut chain = RawChain::new(CHAIN);
        for day in [DAYS[0], DAYS[0], DAYS[2]] {
            chain.push(&format!("{day}T10:00:00.000000Z"), json!({ "kind": kind }));
        }
        chain
    };
    for (sealed, removed) in [("system", 2), ("other", 0)] {
        let places = Places::new();
        for day in &DAYS[..2] {
            put(&places, &format!("audit-keys/{day}.json"), b"{}");
        }
        chain_of("system").write_groups(&places.durable, &[1, 2]);
        let seal = [("2026-11-27T10:01:00.000000Z", 0, 3)];
        write_seals(&places, 9, &[&chain_of(sealed)], &seal);
        block_on(publish_key(&places));
        let replica = block_on(places.replica(7));
        let (days, alarms) = check(&places, &replica);
        assert_eq!(days.len(), removed, "{sealed}");
        assert_eq!(alarms.contains(&"audit_integrity_broken"), removed == 0);
        let groups = keys(&places, &format!("audit/{CHAIN}/")).len();
        assert_eq!(groups, if removed == 0 { 2 } else { 1 }, "{sealed}");
    }
}

#[test]
fn aud_9_9a_a_summary_that_is_not_valid_keeps_the_day_with_or_without_records() {
    let old = json!({
        "chain_id": CHAIN, "period": "2026-11-25", "first_seq": 1, "last_seq": 2,
        "last_hash": sha256(b"old"),
    });
    let old = canonical_json(&old).unwrap();
    for whole in [true, false] {
        let places = Places::new();
        chain_of_three_days(&places, CHAIN);
        if !whole {
            rewrite(&places.durable, CHAIN, Vec::clear);
        }
        let key = summary_key(CHAIN, "2026-11-25");
        put(&places, key.as_str(), old.as_bytes());
        let replica = block_on(places.replica(7));
        let (removed, alarms) = check(&places, &replica);
        assert!(!removed.contains(&"2026-11-25".to_owned()));
        assert!(alarms.contains(&"audit_integrity_broken"));
        assert!(keys(&places, "audit-keys/").contains(&"audit-keys/2026-11-25.json".to_owned()));
        assert_eq!(
            keys(&places, &format!("audit/{CHAIN}/")).len(),
            if whole { 6 } else { 0 }
        );
    }
}

#[test]
fn aud_9_3a_nothing_is_deleted_when_the_key_of_the_summary_cannot_be_read_back() {
    let places = Places::new();
    chain_of_three_days(&places, CHAIN);
    let replica = block_on(places.replica(7));
    // Another key of the place, so that its seals verify, and an object that is not a key where
    // the one that signs the summaries belongs: its publication changes nothing.
    let rotated = SealKey::from_pkcs8(&pkcs8(3)).unwrap();
    let digits = rotated.kid().trim_start_matches("sha256:").to_owned();
    let place = ObjectKey::new(&format!("seal-keys/{digits}.json")).unwrap();
    places
        .seals
        .objects
        .lock()
        .unwrap()
        .insert(place, b"{}".to_vec());
    let seals = ExpirySeals {
        place: places.seals_store(),
        key: rotated,
    };
    let (expiry, alarms) = expiry_over(
        &places,
        places.durable_store(),
        seals,
        Arc::clone(&replica.log) as _,
        replica.chain_id(),
    );
    let before = places.durable.objects.lock().unwrap().clone();
    assert!(block_on(expiry.check()).is_err());
    // Only the claim of the day is written (AUD-9.8): every object is there, as it was.
    let mut after = places.durable.objects.lock().unwrap().clone();
    after.retain(|key, _| !key.as_str().starts_with("audit-expiry/"));
    assert!(after == before, "an object was written, changed or deleted");
    assert_whole(&places, CHAIN);
    assert!(!alarms.reported().contains(&"audit_integrity_broken"));
}

#[test]
fn aud_7_2_aud_9_3a_test_case_24_the_summaries_of_both_keys_are_valid() {
    let places = Places::new();
    chain_of_three_days(&places, CHAIN);
    let replica = block_on(places.replica(7));
    let first = Expiry::new(
        places.durable_store(),
        expiry_seals(&places),
        Time(Arc::clone(&places.time)),
        Arc::clone(&replica.log) as _,
        replica.chain_id(),
        NonZeroU32::new(2).unwrap(),
        Arc::new(Alarms::default()),
    );
    assert_eq!(block_on(first.check()).unwrap().removed.len(), 1);
    let rotated = ExpirySeals {
        place: places.seals_store(),
        key: SealKey::from_pkcs8(&pkcs8(3)).unwrap(),
    };
    let new_kid = rotated.key.kid().to_owned();
    block_on(publish_seal_key(&rotated.place, &rotated.key)).unwrap();
    let (second, alarms) = expiry_over(
        &places,
        places.durable_store(),
        rotated,
        Arc::clone(&replica.log) as _,
        replica.chain_id(),
    );
    assert_eq!(block_on(second.check()).unwrap().removed.len(), 1);
    assert_eq!(alarms.reported().len(), 0);
    let kids: Vec<String> = DAYS[..2]
        .iter()
        .map(|day| {
            let objects = places.durable.objects.lock().unwrap();
            let summary: Value =
                serde_json::from_slice(&objects[&summary_key(CHAIN, day)]).unwrap();
            summary["kid"].as_str().unwrap().to_owned()
        })
        .collect();
    assert_eq!(kids, [expiry_seals(&places).key.kid().to_owned(), new_kid]);
    assert_eq!(verify(&places).discrepancy, None);
}

/// A replica with five sealed records of 2026-11-28, closed.
fn sealed_replica(places: &Places) -> Replica {
    block_on(async {
        publish_key(places).await;
        let replica = places.replica(7).await;
        for number in 1..=4 {
            replica.log.record(&start(number)).await.unwrap();
        }
        replica.sealer.shutdown().await.unwrap();
        replica
    })
}

#[test]
fn aud_9_3a_test_case_22_a_summary_without_a_signature_is_a_discrepancy_whatever_the_chain_holds() {
    type Change = fn(&mut Vec<Map<String, Value>>);
    let changes: [Change; 3] = [
        |records| records.retain(|record| record["seq"].as_u64() > Some(3)),
        |records| {
            for record in records.iter_mut().filter(|record| record["seq"] == 2) {
                record.insert("door".to_owned(), json!("mcp"));
            }
        },
        Vec::clear,
    ];
    for (change, last_seq) in changes.into_iter().zip([3, 3, 6]) {
        let places = Places::new();
        let chain_id = sealed_replica(&places).chain_id();
        let records = places.chain(&chain_id);
        assert_eq!(records.len(), 6);
        assert_eq!(verify(&places).discrepancy, None);
        let summary = json!({
            "chain_id": chain_id, "period": "2026-11-27", "first_seq": 1,
            "last_seq": last_seq, "last_hash": records[last_seq - 1]["hash"],
        });
        let key = summary_key(&chain_id, "2026-11-27");
        put(&places, key.as_str(), summary.to_string().as_bytes());
        rewrite(&places.durable, &chain_id, change);
        let expected = Some(broken_summary(&chain_id, last_seq as u64));
        assert_eq!(verify(&places).discrepancy, expected);
    }
}

#[test]
fn aud_9_9a_test_case_23_records_whose_hash_is_not_their_own_are_kept() {
    let places = Places::new();
    let changed = sealed_replica(&places).chain_id();
    rewrite(&places.durable, &changed, |records| {
        for record in records {
            record.insert("time".to_owned(), json!("2026-11-20T10:00:00.000000Z"));
        }
    });
    let before = places.chain(&changed);
    let replica = block_on(places.replica(8));
    let (removed, alarms) = check(&places, &replica);
    assert_eq!(removed, Vec::<String>::new());
    assert!(alarms.contains(&"audit_integrity_broken"));
    assert_eq!(places.chain(&changed), before);
    assert_eq!(keys(&places, "audit-summaries/"), Vec::<String>::new());
    assert!(verify(&places).discrepancy.is_some());
}
