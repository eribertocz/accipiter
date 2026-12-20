//! Seals and the final record, with in-memory places and the clock of the ports, never real
//! time (AUD-6.4, AUD-7.1 to AUD-7.4, AUD-7.6; test cases 3 to 6 and 19 to 21 of
//! `chain-and-seals.md`).

#![cfg(test)]

mod common;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use accipiter_audit::{AuditError, SealRound};
use accipiter_contracts::canonical::canonical_json;
use accipiter_contracts::documents::audit_seal::AuditSeal;
use accipiter_ports::{
    ConditionalWrite, ObjectEntry, ObjectKey, ObjectStore, ReadinessProbe, StoreError,
    StoredObject, Version,
};
use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use common::seals::{Places, action, head, number, pkcs8, sha256};
use common::{Shared, block_on, start};
use serde_json::{Value, json};

#[test]
fn aud_7_1a_test_case_19_a_seal_is_its_canonical_form_signed_by_its_kid() {
    let places = Places::new();
    block_on(async {
        let replica = places.replica(7).await;
        let before = places.chain(&replica.chain_id());
        assert_eq!(
            replica.sealer.tick().await,
            Ok(SealRound::Stored(number(1)))
        );
        let seals = places.seals();
        assert_eq!(seals.len(), 1);
        let (key, bytes) = &seals[0];
        assert_eq!(key, "seals/00000000000000000001.json");
        let value: Value = serde_json::from_slice(bytes).unwrap();
        assert_eq!(canonical_json(&value).unwrap().as_bytes(), bytes.as_slice());
        accipiter_contracts::read_value::<AuditSeal>(&value).unwrap();
        let mut seal = places.seal(0);
        assert_eq!(seal["contract"], "accipiter.audit_seal");
        assert_eq!(seal["seal_seq"], 1);
        assert_eq!(seal["time"], "2026-11-28T12:00:03.100000Z");
        assert_eq!(seal["chains"], json!([head(&before)]));
        assert!(!seal.contains_key("tsa_token"));
        let pair = Ed25519KeyPair::from_pkcs8(&pkcs8(9)).unwrap();
        let public_key = pair.public_key().as_ref().to_vec();
        assert_eq!(seal["kid"], sha256(&public_key));
        assert_eq!(seal["kid"], replica.sealer.kid());
        let signature = seal.remove("signature").unwrap();
        let signature = decode_base64(signature.as_str().unwrap());
        let unsigned = canonical_json(&Value::Object(seal)).unwrap();
        UnparsedPublicKey::new(&ED25519, &public_key)
            .verify(unsigned.as_bytes(), &signature)
            .unwrap();
        let after = places.chain(&replica.chain_id());
        assert_eq!(after.len(), before.len() + 1);
        assert_eq!(action(after.last().unwrap()), Some("seal_issued"));
        assert_eq!(after.last().unwrap()["kind"], "system");
    });
}

/// Standard base64 with padding (RFC 4648, section 4).
fn decode_base64(text: &str) -> Vec<u8> {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut bits = 0_u32;
    let mut count = 0;
    let mut bytes = Vec::new();
    for character in text.bytes().filter(|character| *character != b'=') {
        let index = ALPHABET
            .iter()
            .position(|letter| *letter == character)
            .unwrap();
        bits = (bits << 6) | u32::try_from(index).unwrap();
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push(u8::try_from((bits >> count) & 0xff).unwrap());
        }
    }
    bytes
}

#[test]
fn aud_7_1a_test_case_21_the_second_seal_carries_the_hash_of_the_first() {
    let places = Places::new();
    block_on(async {
        let replica = places.replica(7).await;
        assert_eq!(
            replica.sealer.tick().await,
            Ok(SealRound::Stored(number(1)))
        );
        replica.log.record(&start(1)).await.unwrap();
        places.advance(Duration::from_secs(60));
        assert_eq!(
            replica.sealer.tick().await,
            Ok(SealRound::Stored(number(2)))
        );
        let seals = places.seals();
        assert_eq!(seals[1].0, "seals/00000000000000000002.json");
        assert_eq!(places.seal(0)["prev_seal_hash"], Value::Null);
        assert_eq!(places.seal(1)["prev_seal_hash"], sha256(&seals[0].1));
        let chain = places.chain(&replica.chain_id());
        assert_eq!(
            places.seal(1)["chains"],
            json!([head(&chain[..chain.len() - 1])])
        );
    });
}

#[test]
fn aud_7_1_a_chain_without_new_records_is_not_sealed_again() {
    let places = Places::new();
    block_on(async {
        let first = places.replica(7).await;
        let second = places.replica(8).await;
        assert_eq!(first.sealer.tick().await, Ok(SealRound::Stored(number(1))));
        places.advance(Duration::from_secs(60));
        assert_eq!(first.sealer.tick().await, Ok(SealRound::Stored(number(2))));
        let chains = places.seal(1)["chains"].as_array().unwrap().clone();
        assert_eq!(chains.len(), 1);
        assert_eq!(chains[0]["chain_id"], first.chain_id());
        drop(second);
    });
}

#[test]
fn aud_7_1_test_case_4_one_seal_covers_the_chains_of_two_replicas() {
    let places = Places::new();
    block_on(async {
        let first = places.replica(7).await;
        let second = places.replica(8).await;
        second.log.record(&start(1)).await.unwrap();
        assert_ne!(first.chain_id(), second.chain_id());
        assert_eq!(first.sealer.tick().await, Ok(SealRound::Stored(number(1))));
        let mut heads = vec![
            head(&places.chain(&first.chain_id())[..1]),
            head(&places.chain(&second.chain_id())),
        ];
        heads.sort_by(|left, right| {
            left["chain_id"]
                .as_str()
                .unwrap()
                .cmp(right["chain_id"].as_str().unwrap())
        });
        assert_eq!(places.seal(0)["chains"], json!(heads));
    });
}

#[test]
fn aud_7_6_one_seal_number_is_issued_per_interval() {
    let places = Places::new();
    block_on(async {
        let first = places.replica(7).await;
        let second = places.replica(8).await;
        first.sealer.tick().await.unwrap();
        second.sealer.tick().await.unwrap();
        for _ in 0..3 {
            places.advance(Duration::from_secs(60));
            let before = places.seals().len();
            first.log.record(&start(1)).await.unwrap();
            second.log.record(&start(2)).await.unwrap();
            let rounds = [
                first.sealer.tick().await.unwrap(),
                second.sealer.tick().await.unwrap(),
            ];
            assert_eq!(places.seals().len(), before + 1, "{rounds:?}");
            assert!(rounds.contains(&SealRound::SealedByAnother), "{rounds:?}");
        }
    });
}

/// A seals place whose next listing is stale: it shows no seal, as a replica that has not yet
/// seen the seal another one just stored.
struct StaleListing {
    inner: Shared,
    stale: Arc<AtomicBool>,
}

impl ObjectStore for StaleListing {
    async fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> Result<ConditionalWrite, StoreError> {
        self.inner.create(key, bytes).await
    }

    async fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> Result<ConditionalWrite, StoreError> {
        self.inner.update(key, bytes, expected).await
    }

    async fn read(&self, key: &ObjectKey) -> Result<Option<StoredObject>, StoreError> {
        self.inner.read(key).await
    }

    async fn list(&self, prefix: Option<&ObjectKey>) -> Result<Vec<ObjectEntry>, StoreError> {
        if self.stale.swap(false, Ordering::SeqCst) {
            return Ok(Vec::new());
        }
        self.inner.list(prefix).await
    }
}

#[test]
fn aud_7_6_test_case_20_the_second_replica_reads_the_first_seal_and_issues_the_next() {
    let places = Places::new();
    block_on(async {
        let first = places.replica(7).await;
        let stale = Arc::new(AtomicBool::new(false));
        let listing = StaleListing {
            inner: places.seals_store(),
            stale: Arc::clone(&stale),
        };
        let second = places.replica_with(8, listing).await;
        assert_eq!(first.sealer.tick().await, Ok(SealRound::Stored(number(1))));
        let first_seal = places.seals()[0].1.clone();
        second.log.record(&start(1)).await.unwrap();
        stale.store(true, Ordering::SeqCst);
        assert_eq!(second.sealer.tick().await, Ok(SealRound::Stored(number(2))));
        let seals = places.seals();
        assert_eq!(seals.len(), 2);
        assert_eq!(seals[0].1, first_seal, "nothing is overwritten");
        assert_eq!(places.seal(1)["prev_seal_hash"], sha256(&first_seal));
        let second_chain = places.chain(&second.chain_id());
        let sealed = places.seal(1)["chains"]
            .as_array()
            .unwrap()
            .iter()
            .find(|chain| chain["chain_id"] == second.chain_id())
            .unwrap()
            .clone();
        assert_eq!(sealed, head(&second_chain[..2]));
    });
}

#[test]
fn aud_6_4_an_orderly_shutdown_writes_the_final_record_then_the_last_seal() {
    let places = Places::new();
    block_on(async {
        let replica = places.replica(7).await;
        replica.log.record(&start(1)).await.unwrap();
        assert_eq!(
            replica.sealer.shutdown().await,
            Ok(SealRound::Stored(number(1)))
        );
        let chain = places.chain(&replica.chain_id());
        assert_eq!(action(chain.last().unwrap()), Some("shutdown"));
        assert_eq!(places.seal(0)["chains"], json!([head(&chain)]));
        assert_eq!(
            replica.log.record(&start(2)).await,
            Err(AuditError::Unavailable)
        );
        assert_eq!(places.chain(&replica.chain_id()).len(), chain.len());
    });
}

#[test]
fn aud_6_4_test_case_3_a_killed_replica_leaves_no_final_record() {
    let places = Places::new();
    block_on(async {
        let replica = places.replica(7).await;
        replica.log.record(&start(1)).await.unwrap();
        replica.sealer.tick().await.unwrap();
        let chain_id = replica.chain_id();
        drop(replica);
        let chain = places.chain(&chain_id);
        assert!(
            chain
                .iter()
                .all(|record| action(record) != Some("shutdown"))
        );
    });
}

#[test]
fn aud_7_4_test_case_5_the_seals_place_down_for_ten_minutes_keeps_serving_with_an_alarm() {
    let places = Places::new();
    block_on(async {
        let replica = places.replica(7).await;
        places.seals.down.store(true, Ordering::SeqCst);
        for minute in 1..=10_u16 {
            places.advance(Duration::from_secs(60));
            assert_eq!(replica.sealer.tick().await, Err(AuditError::Unavailable));
            replica.log.record(&start(minute)).await.unwrap();
            assert!(replica.log.is_ready());
            assert!(replica.log.is_available().await);
        }
        assert_eq!(replica.sealer.delay(), Duration::from_secs(600));
        assert_eq!(places.seals().len(), 0);
        places.seals.down.store(false, Ordering::SeqCst);
        places.advance(Duration::from_secs(60));
        assert_eq!(
            replica.sealer.tick().await,
            Ok(SealRound::Stored(number(1)))
        );
        let chain = places.chain(&replica.chain_id());
        assert_eq!(
            places.seal(0)["chains"],
            json!([head(&chain[..chain.len() - 1])])
        );
        assert_eq!(replica.sealer.delay(), Duration::ZERO);
        assert_eq!(
            *replica.reports.alarms.lock().unwrap(),
            1,
            "one alarm while it lasts"
        );
        let delays = replica.reports.delays.lock().unwrap().clone();
        assert_eq!(delays.len(), 11);
        assert_eq!(delays[9], Duration::from_secs(600));
        assert_eq!(delays[10], Duration::ZERO);
    });
}

#[test]
fn aud_7_4_test_case_6_the_seals_place_down_for_more_than_an_hour_stops_serving() {
    let places = Places::new();
    block_on(async {
        let replica = places.replica(7).await;
        places.seals.down.store(true, Ordering::SeqCst);
        for _ in 0..60 {
            places.advance(Duration::from_secs(60));
            let _ = replica.sealer.tick().await;
        }
        replica.log.record(&start(1)).await.unwrap();
        places.advance(Duration::from_secs(1));
        assert_eq!(
            replica.log.record(&start(2)).await,
            Err(AuditError::Unavailable)
        );
        assert!(!replica.log.is_ready());
        assert!(!replica.log.is_available().await);
        places.seals.down.store(false, Ordering::SeqCst);
        places.advance(Duration::from_secs(59));
        assert_eq!(
            replica.sealer.tick().await,
            Ok(SealRound::Stored(number(1)))
        );
        replica.log.record(&start(3)).await.unwrap();
        assert!(replica.log.is_ready());
        assert!(replica.log.is_available().await);
    });
}

#[test]
fn aud_7_3_seals_are_written_only_to_the_seals_place() {
    let places = Places::new();
    block_on(async {
        let replica = places.replica(7).await;
        replica.sealer.tick().await.unwrap();
        assert!(
            places
                .durable
                .stored()
                .iter()
                .all(|(key, _)| key.as_str().starts_with("audit/"))
        );
        assert!(
            places
                .seals()
                .iter()
                .all(|(key, _)| key.starts_with("seals/"))
        );
        assert_eq!(places.seals.updates.load(Ordering::SeqCst), 0);
    });
}
