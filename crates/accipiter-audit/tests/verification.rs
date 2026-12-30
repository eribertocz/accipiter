//! Verification of the chains and seals over in-memory places, with only the stores and public
//! keys (AUD-8.3, AUD-8.3a, AUD-8.3b, AUD-8.4; test cases 1 to 4 and 4a to 4e of
//! `reading-and-expiry.md`, and 2, 3 and 11 of `chain-and-seals.md`).

#![cfg(test)]

mod common;

use std::time::Duration;

use accipiter_audit::{SealKey, SealKeySet, publish_seal_key, verify_places};
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{AuditReader, Discrepancy, DiscrepancyKind, ObjectKey, Verification};
use common::raw::RawChain;
use common::reading::{publish_key, reader, rewrite, test_day};
use common::seals::{Places, Replica, pkcs8, sha256};
use common::{block_on, recomputed_hash, start};
use serde_json::{Value, json};

/// A replica with records and a seal, then more records, closed when `closed`.
async fn sealed_replica(places: &Places, closed: bool) -> Replica {
    let replica = places.replica(7).await;
    for number in 1..=4 {
        replica.log.record(&start(number)).await.unwrap();
    }
    replica.sealer.tick().await.unwrap();
    places.advance(Duration::from_secs(60));
    replica.log.record(&start(5)).await.unwrap();
    if closed {
        replica.sealer.shutdown().await.unwrap();
    }
    replica
}

fn verify(places: &Places) -> Verification {
    let (reading, _) = reader(places);
    block_on(reading.verify(&test_day())).unwrap()
}

fn record(kind: DiscrepancyKind, chain_id: &str, seq: u64) -> Discrepancy {
    Discrepancy::Record {
        kind,
        chain_id: chain_id.to_owned(),
        seq,
    }
}

fn seal(kind: DiscrepancyKind, seal_seq: u64) -> Discrepancy {
    Discrepancy::Seal { kind, seal_seq }
}

#[test]
fn aud_8_4a_test_case_4e_an_intact_range_with_a_closed_chain() {
    let places = Places::new();
    block_on(async {
        publish_key(&places).await;
        sealed_replica(&places, true).await;
    });
    assert_eq!(
        verify(&places),
        Verification {
            discrepancy: None,
            open_chains: Vec::new(),
            timestamps: accipiter_ports::TimestampReport::default(),
        }
    );
}

#[test]
fn aud_8_3a_test_case_4b_and_chain_and_seals_3_a_running_or_killed_replica_is_open() {
    let places = Places::new();
    let chain_id = block_on(async {
        publish_key(&places).await;
        sealed_replica(&places, false).await.chain_id()
    });
    let verification = verify(&places);
    assert_eq!(verification.discrepancy, None);
    assert_eq!(verification.open_chains, [chain_id]);
}

#[test]
fn aud_8_3_test_cases_1_and_4a_one_altered_character_points_at_its_record_and_raises_the_alarm() {
    let places = Places::new();
    let chain_id = block_on(async {
        publish_key(&places).await;
        sealed_replica(&places, true).await.chain_id()
    });
    rewrite(&places.durable, &chain_id, |records| {
        for record in records.iter_mut().filter(|record| record["seq"] == 3) {
            record.insert("door".to_owned(), json!("mcp"));
        }
    });
    let (reading, alarms) = reader(&places);
    let verification = block_on(reading.verify(&test_day())).unwrap();
    assert_eq!(
        verification.discrepancy,
        Some(record(DiscrepancyKind::RecordHash, &chain_id, 3))
    );
    assert_eq!(alarms.reported(), ["audit_integrity_broken"]);
}

#[test]
fn aud_8_3_test_case_2_a_deleted_intermediate_record_is_a_gap() {
    let places = Places::new();
    let chain_id = block_on(async {
        publish_key(&places).await;
        sealed_replica(&places, true).await.chain_id()
    });
    rewrite(&places.durable, &chain_id, |records| {
        records.retain(|record| record["seq"] != 3);
    });
    assert_eq!(
        verify(&places).discrepancy,
        Some(record(DiscrepancyKind::SequenceGap, &chain_id, 4))
    );
}

#[test]
fn aud_8_3_test_case_3_deleted_last_records_are_found_through_the_last_seal() {
    let places = Places::new();
    let chain_id = block_on(async {
        publish_key(&places).await;
        sealed_replica(&places, true).await.chain_id()
    });
    let first_seal = ObjectKey::new("seals/00000000000000000001.json").unwrap();
    let bytes = places.seals.objects.lock().unwrap()[&first_seal].clone();
    let document: Value = serde_json::from_slice(&bytes).unwrap();
    let last_sealed = document["chains"][0]["seq"].as_u64().unwrap();
    rewrite(&places.durable, &chain_id, |records| {
        records.retain(|record| record["seq"].as_u64().unwrap() < last_sealed);
    });
    assert_eq!(
        verify(&places).discrepancy,
        Some(seal(DiscrepancyKind::SealMismatch, 1))
    );
}

#[test]
fn aud_7_3_chain_and_seals_case_2_a_chain_rewritten_whole_is_found_through_the_seals() {
    let places = Places::new();
    let chain_id = block_on(async {
        publish_key(&places).await;
        sealed_replica(&places, true).await.chain_id()
    });
    let previous: std::sync::Mutex<Option<Value>> = std::sync::Mutex::new(None);
    rewrite(&places.durable, &chain_id, |records| {
        let mut previous = previous.lock().unwrap();
        for record in records.iter_mut() {
            if record["seq"].as_u64().unwrap() >= 2 {
                if record["seq"] == 2 {
                    record.insert("door".to_owned(), json!("sql"));
                }
                if let Some(previous) = previous.as_ref() {
                    record.insert("prev_hash".to_owned(), previous.clone());
                }
                let hash = recomputed_hash(record);
                record.insert("hash".to_owned(), json!(hash));
            }
            *previous = Some(record["hash"].clone());
        }
    });
    assert_eq!(
        verify(&places).discrepancy,
        Some(seal(DiscrepancyKind::SealMismatch, 1))
    );
}

#[test]
fn aud_8_3b_test_case_4c_a_seal_whose_key_is_not_in_seal_keys_fails_its_signature() {
    let places = Places::new();
    block_on(sealed_replica(&places, true));
    assert_eq!(
        verify(&places).discrepancy,
        Some(seal(DiscrepancyKind::SealSignature, 1))
    );
}

#[test]
fn aud_8_3a_a_missing_seal_breaks_the_chaining_of_the_next() {
    let places = Places::new();
    block_on(async {
        publish_key(&places).await;
        sealed_replica(&places, true).await;
    });
    let first = ObjectKey::new("seals/00000000000000000001.json").unwrap();
    places.seals.objects.lock().unwrap().remove(&first).unwrap();
    assert_eq!(
        verify(&places).discrepancy,
        Some(seal(DiscrepancyKind::SealChaining, 2))
    );
}

#[test]
fn aud_8_3b_the_public_key_is_written_once_as_an_rfc_8037_jwk() {
    let places = Places::new();
    let key = SealKey::from_pkcs8(&pkcs8(9)).unwrap();
    block_on(async {
        publish_seal_key(&places.seals_store(), &key).await.unwrap();
        publish_seal_key(&places.seals_store(), &key).await.unwrap();
    });
    let stored = places.seals();
    assert_eq!(stored.len(), 1);
    let digits = key.kid().strip_prefix("sha256:").unwrap();
    assert_eq!(stored[0].0, format!("seal-keys/{digits}.json"));
    let jwk: Value = serde_json::from_slice(&stored[0].1).unwrap();
    assert_eq!(
        canonical_json(&jwk).unwrap().as_bytes(),
        stored[0].1.as_slice()
    );
    assert_eq!(jwk["kty"], "OKP");
    assert_eq!(jwk["crv"], "Ed25519");
    assert_eq!(jwk["kid"], key.kid());
    let set = SealKeySet::from_jwks(format!(r#"{{"keys": [{jwk}]}}"#).as_bytes()).unwrap();
    assert_ne!(set, SealKeySet::default());
}

#[test]
fn aud_8_4_test_cases_4_and_4d_without_a_running_accipiter_only_the_trusted_keys_count() {
    let places = Places::new();
    let key = SealKey::from_pkcs8(&pkcs8(9)).unwrap();
    let other = SealKey::from_pkcs8(&pkcs8(3)).unwrap();
    block_on(async {
        publish_seal_key(&places.seals_store(), &key).await.unwrap();
        sealed_replica(&places, true).await;
    });
    let jwks = |key: &SealKey| {
        let stored = places.seals();
        let digits = key.kid().strip_prefix("sha256:").unwrap().to_owned();
        let found = stored.iter().find(|(name, _)| name.contains(&digits));
        found.map(|(_, bytes)| String::from_utf8(bytes.clone()).unwrap())
    };
    let trusted =
        SealKeySet::from_jwks(format!(r#"{{"keys": [{}]}}"#, jwks(&key).unwrap()).as_bytes())
            .unwrap();
    let durable = places.durable_store();
    let seals = places.seals_store();
    let intact = block_on(verify_places(&durable, &seals, &trusted, &test_day())).unwrap();
    assert_eq!(intact.discrepancy, None);
    block_on(publish_seal_key(&seals, &other)).unwrap();
    let foreign = format!(
        r#"{{"keys": [{{"kty": "OKP", "crv": "Ed25519", "x": "{}"}}]}}"#,
        jwks(&other)
            .map(|jwk| serde_json::from_str::<Value>(&jwk).unwrap()["x"]
                .as_str()
                .unwrap()
                .to_owned())
            .unwrap()
    );
    let untrusted = SealKeySet::from_jwks(foreign.as_bytes()).unwrap();
    let broken = block_on(verify_places(&durable, &seals, &untrusted, &test_day())).unwrap();
    assert_eq!(
        broken.discrepancy,
        Some(seal(DiscrepancyKind::SealSignature, 1))
    );
    assert!(SealKeySet::from_jwks(b"{}").is_err());
    assert_eq!(sha256(b"").len(), 71);
}

#[test]
fn aud_6_5_chain_and_seals_case_11_an_object_that_is_not_an_array_breaks_the_chain() {
    let places = Places::new();
    let mut chain = RawChain::new("0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a01");
    for second in 0..3 {
        chain.push(
            &format!("2026-11-28T10:00:{second:02}.000000Z"),
            json!({ "kind": "system", "asked": { "action": "startup" } }),
        );
    }
    chain.write_group(&places.durable, 0..2);
    chain.write_outside_an_array(&places.durable, 2);
    let before = places.durable.stored();
    assert_eq!(
        verify(&places).discrepancy,
        Some(Discrepancy::Record {
            kind: DiscrepancyKind::RecordHash,
            chain_id: chain.chain_id.clone(),
            seq: 3,
        })
    );
    assert_eq!(places.durable.stored(), before, "no object is changed");
}

#[test]
fn aud_8_3_a_chain_with_an_object_that_is_not_a_group_is_in_every_range() {
    let places = Places::new();
    let mut chain = RawChain::new("0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0001");
    for number in 1..=2 {
        let body = common::raw::request_end(number, "someone", "api", "ok");
        chain.push("2026-11-01T10:00:00.000000Z", body);
    }
    let later = common::reading::range("2026-11-20T00:00:00Z", "2026-11-21T00:00:00Z");
    let verified = || {
        block_on(reader(&places).0.verify(&later))
            .unwrap()
            .discrepancy
    };
    chain.write_groups(&places.durable, &[1; 2]);
    assert_eq!(verified(), None);
    chain.write_outside_an_array(&places.durable, 1);
    let broken = record(DiscrepancyKind::RecordHash, &chain.chain_id, 2);
    assert_eq!(verified(), Some(broken));
    chain.write_outside_an_array(&places.durable, 0);
    let broken = record(DiscrepancyKind::RecordHash, &chain.chain_id, 1);
    assert_eq!(verified(), Some(broken));
}
