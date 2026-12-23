//! RCP-4.5, RCP-4.6 and RCP-6.2a: verifying a receipt against the published keys, after a
//! rotation and after a revocation (test cases 6, 7 and 15 of `user-receipt.md`; 1, 12, 14 and
//! 15 of `levels-and-functions.md`).

#![cfg(test)]

mod common;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_contracts::SignedReceipt;
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{
    Clock, InvalidReceipt, KeyStanding, MonotonicInstant, ReceiptCheck, ReceiptIssuer, TestClock,
    UtcTimestamp, VerifyFailure, VerifyNotice,
};
use accipiter_receipt::{
    CompactReceipt, PublishedKeys, ReceiptComponent, ReceiptInputs, ReceiptSigner, Revocation,
    receipt_key_set, record_revocations, user_receipt, verify_receipt,
};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};
use common::{
    COMPUTED_AT, DELIVERED_AT, FIRST_KID, FIRST_SEED, SECOND_SEED, Shared, at, block_on, clock,
    inputs, key, pkcs8, table,
};
use serde_json::{Value, json};

/// One day, in nanoseconds.
const DAY: i128 = 86_400_000_000_000;

/// 2026-11-28T10:00:00Z, in nanoseconds since the Unix epoch.
const TEN: i128 = 1_795_860_000_000_000_000;

fn signer(seed: &str, store: &Shared, now: i128) -> ReceiptSigner<Shared, TestClock> {
    ReceiptSigner::new(key(seed), store.clone(), clock(now))
}

fn delivered(at_instant: i128) -> ReceiptInputs {
    ReceiptInputs {
        computed_at: at(at_instant),
        delivered_at: at(at_instant),
        ..inputs()
    }
}

fn signed(seed: &str, store: &Shared, now: i128, receipt: ReceiptInputs) -> SignedReceipt {
    block_on(signer(seed, store, now).sign(&user_receipt(receipt).unwrap())).unwrap()
}

/// What Verify answers for `receipt` against the keys of `store`, at `now`.
fn verify(store: &Shared, now: i128, receipt: &str) -> Result<ReceiptCheck, VerifyFailure> {
    let component = ReceiptComponent::new(signer(SECOND_SEED, store, now));
    block_on(component.verify(receipt))
}

fn valid(check: Result<ReceiptCheck, VerifyFailure>) -> accipiter_ports::ValidReceipt {
    match check {
        Ok(ReceiptCheck::Valid(valid)) => valid,
        other => panic!("not valid: {other:?}"),
    }
}

fn invalid(store: &Shared, receipt: &str) -> InvalidReceipt {
    match verify(store, COMPUTED_AT, receipt) {
        Ok(ReceiptCheck::Invalid(reason)) => reason,
        other => panic!("not invalid: {other:?}"),
    }
}

#[test]
fn rcp_6_2a_a_receipt_of_a_published_key_is_valid_with_its_key_in_force() {
    let store = Shared::default();
    let receipt = signed(FIRST_SEED, &store, COMPUTED_AT, inputs());
    let found = valid(verify(&store, COMPUTED_AT, receipt.as_str()));
    assert_eq!(found.receipt_id, common::REQUEST_ID);
    assert_eq!(found.kid, FIRST_KID);
    assert_eq!(found.standing, KeyStanding::InForce);
    assert_eq!(found.notices, []);
    assert_eq!(found.audit_link.seq.get(), 48_213);
    assert_eq!(
        found.audit_link.chain_id,
        "0193a1b0-1111-7222-8333-444455556666"
    );
}

#[test]
fn rcp_6_2a_test_case_15_a_live_table_receipt_cannot_be_repeated() {
    let store = Shared::default();
    let live = ReceiptInputs {
        tables_read: vec![table("sales", None)],
        ..inputs()
    };
    let receipt = signed(FIRST_SEED, &store, COMPUTED_AT, live);
    let found = valid(verify(&store, COMPUTED_AT, receipt.as_str()));
    assert_eq!(found.notices, [VerifyNotice::RepeatUnavailable]);
}

#[test]
fn rcp_6_2a_a_receipt_past_its_repeat_validity_cannot_be_repeated() {
    let store = Shared::default();
    let receipt = signed(FIRST_SEED, &store, COMPUTED_AT, inputs());
    let later = common::READABLE_UNTIL + 1_000;
    let found = valid(verify(&store, later, receipt.as_str()));
    assert_eq!(found.notices, [VerifyNotice::RepeatUnavailable]);
    let found = valid(verify(&store, common::READABLE_UNTIL, receipt.as_str()));
    assert_eq!(found.notices, []);
}

#[test]
fn rcp_6_2_test_case_1_a_receipt_altered_by_one_character_is_not_valid() {
    let store = Shared::default();
    let receipt = signed(FIRST_SEED, &store, COMPUTED_AT, inputs());
    let text = receipt.as_str();
    let first_dot = text.find('.').unwrap();
    let last_dot = text.rfind('.').unwrap();
    for (position, expected) in [
        (first_dot + 20, InvalidReceipt::BadSignature),
        (text.len() - 1, InvalidReceipt::BadSignature),
        (last_dot + 1, InvalidReceipt::BadSignature),
        (first_dot - 1, InvalidReceipt::MalformedHeader),
    ] {
        let mut altered = text.as_bytes().to_vec();
        altered[position] = if altered[position] == b'A' {
            b'B'
        } else {
            b'A'
        };
        let altered = String::from_utf8(altered).unwrap();
        assert_eq!(invalid(&store, &altered), expected, "at {position}");
    }
}

#[test]
fn rcp_6_2a_test_case_12_a_kid_that_is_not_published_is_an_unknown_key() {
    let published = Shared::default();
    signed(SECOND_SEED, &published, COMPUTED_AT, inputs());
    let receipt = signed(FIRST_SEED, &Shared::default(), COMPUTED_AT, inputs());
    assert_eq!(
        invalid(&published, receipt.as_str()),
        InvalidReceipt::UnknownKey
    );
}

/// A compact JWS of `header` and `payload` signed with the first key.
fn forged(header: &Value, payload: &[u8]) -> String {
    let pair = Ed25519KeyPair::from_pkcs8(&pkcs8(FIRST_SEED)).unwrap();
    assert_eq!(pair.public_key().as_ref().len(), 32);
    let input = format!(
        "{}.{}",
        encode(canonical_json(header).unwrap().as_bytes()),
        encode(payload)
    );
    let signature = pair.sign(input.as_bytes());
    format!("{input}.{}", encode(signature.as_ref()))
}

fn encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let mut padded = [0_u8; 3];
        padded[..chunk.len()].copy_from_slice(chunk);
        let bits = u32::from_be_bytes([0, padded[0], padded[1], padded[2]]);
        for index in 0..=chunk.len() {
            let sextet = (bits >> (18 - 6 * index)) & 0x3f;
            text.push(char::from(ALPHABET[usize::try_from(sextet).unwrap()]));
        }
    }
    text
}

#[test]
fn rcp_6_2a_reasons_follow_their_order() {
    let store = Shared::default();
    signed(FIRST_SEED, &store, COMPUTED_AT, inputs());
    let header = json!({"alg": "EdDSA", "typ": "accipiter-receipt+jws", "kid": FIRST_KID});
    let not_a_receipt = forged(&header, br#"{"contract":"accipiter.receipt"}"#);
    assert_eq!(
        invalid(&store, &not_a_receipt),
        InvalidReceipt::MalformedPayload
    );
    let other_type = json!({"alg": "EdDSA", "typ": "JWT", "kid": FIRST_KID});
    assert_eq!(
        invalid(&store, &forged(&other_type, b"{}")),
        InvalidReceipt::MalformedHeader
    );
    let extra = json!({"alg": "EdDSA", "typ": "accipiter-receipt+jws", "kid": FIRST_KID, "x": 1});
    assert_eq!(
        invalid(&store, &forged(&extra, b"{}")),
        InvalidReceipt::MalformedHeader
    );
    let unknown = json!({"alg": "EdDSA", "typ": "accipiter-receipt+jws", "kid": "other"});
    assert_eq!(
        invalid(&store, &forged(&unknown, b"{}")),
        InvalidReceipt::UnknownKey
    );
}

#[test]
fn rcp_6_2a_a_receipt_that_is_not_three_base64url_parts_is_malformed() {
    let store = Shared::default();
    for text in ["", "a.b", "a.b.c.d", "a.b+.c", "abcde.b.c", "a.b.c\n"] {
        assert_eq!(
            verify(&store, COMPUTED_AT, text),
            Err(VerifyFailure::Malformed),
            "{text:?}"
        );
        assert_eq!(CompactReceipt::parse(text), None);
    }
}

#[test]
fn rcp_4_5_test_cases_6_and_15_a_receipt_of_each_key_verifies_after_a_rotation() {
    let store = Shared::default();
    let old = signed(FIRST_SEED, &store, COMPUTED_AT, inputs());
    let rotated_at = COMPUTED_AT + DAY;
    let new = signed(SECOND_SEED, &store, rotated_at, delivered(rotated_at));
    let keys: Value = serde_json::from_str(&block_on(receipt_key_set(&store)).unwrap()).unwrap();
    assert_eq!(keys["keys"].as_array().unwrap().len(), 2);
    assert_eq!(
        keys["keys"][1]["accipiter_signs_until"],
        keys["keys"][0]["accipiter_signs_from"]
    );
    for receipt in [&old, &new] {
        let found = valid(verify(&store, rotated_at, receipt.as_str()));
        assert_eq!(found.standing, KeyStanding::InForce);
    }
    let rolling = signed(FIRST_SEED, &store, rotated_at, delivered(rotated_at + 1));
    let found = valid(verify(&store, rotated_at, rolling.as_str()));
    assert_eq!(found.standing, KeyStanding::InForce, "RCP-4.5a");
}

/// A clock the test moves while the signer holds it.
#[derive(Debug, Clone)]
struct MovedClock(Arc<TestClock>);

impl Clock for MovedClock {
    fn now_utc(&self) -> UtcTimestamp {
        self.0.now_utc()
    }

    fn now_monotonic(&self) -> MonotonicInstant {
        self.0.now_monotonic()
    }
}

/// The standing of the first receipt of a new key: the replica read the key at `COMPUTED_AT`, the
/// receipt was delivered at `DELIVERED_AT` and it is signed an hour after the read.
fn first_receipt_standing(store: &Shared, down_at_start: bool) -> KeyStanding {
    let time = MovedClock(Arc::new(clock(COMPUTED_AT)));
    let first = ReceiptSigner::new(key(FIRST_SEED), store.clone(), time.clone());
    store.0.down.store(down_at_start, Ordering::SeqCst);
    assert_eq!(block_on(first.record_key()).is_err(), down_at_start);
    store.0.down.store(false, Ordering::SeqCst);
    time.0.advance(Duration::from_hours(1));
    let receipt = block_on(first.sign(&user_receipt(inputs()).unwrap())).unwrap();
    let keys = block_on(first.key_set()).unwrap();
    assert!(
        keys.contains(r#""accipiter_signs_from":"2026-11-28T12:00:03.120000Z""#),
        "the instant the key was read: {keys}"
    );
    valid(verify(store, DELIVERED_AT + DAY, receipt.as_str())).standing
}

#[test]
fn rcp_4_3_the_first_receipt_of_a_new_key_is_in_force() {
    let store = Shared::default();
    assert_eq!(first_receipt_standing(&store, false), KeyStanding::InForce);
}

#[test]
fn rcp_4_3_a_place_closed_at_start_up_keeps_the_instant_the_key_was_read() {
    let store = Shared::default();
    assert_eq!(first_receipt_standing(&store, true), KeyStanding::InForce);
}

#[test]
fn rcp_6_2a_a_receipt_claiming_a_delivery_before_its_key_signed_is_not_in_force() {
    let store = Shared::default();
    let receipt = signed(FIRST_SEED, &store, DELIVERED_AT + DAY, inputs());
    let found = valid(verify(&store, DELIVERED_AT + DAY, receipt.as_str()));
    assert_eq!(found.standing, KeyStanding::BeforeItSigned);
}

#[test]
fn rcp_4_6_test_cases_7_and_14_a_revoked_key_is_in_force_only_before_its_revocation() {
    let store = Shared::default();
    let before = signed(
        FIRST_SEED,
        &store,
        TEN - DAY,
        delivered(TEN - 3_600_000_000_000),
    );
    let after = signed(FIRST_SEED, &store, TEN - DAY, delivered(TEN + 1));
    let revocation = Revocation::new(FIRST_KID, at(TEN)).unwrap();
    block_on(record_revocations(&store, &[revocation])).unwrap();
    let found = valid(verify(&store, TEN + DAY, after.as_str()));
    assert_eq!(found.standing, KeyStanding::Revoked);
    let found = valid(verify(&store, TEN + DAY, before.as_str()));
    assert_eq!(found.standing, KeyStanding::RevokedLater);
}

#[test]
fn rcp_4_6a_test_case_16_a_revocation_is_written_once_and_published() {
    let store = Shared::default();
    signed(FIRST_SEED, &store, TEN - DAY, inputs());
    let first = Revocation::new(FIRST_KID, at(TEN)).unwrap();
    let later = Revocation::new(FIRST_KID, at(TEN + DAY)).unwrap();
    block_on(record_revocations(&store, std::slice::from_ref(&first))).unwrap();
    block_on(record_revocations(&store, &[later])).unwrap();
    let object = store
        .0
        .object(&format!("receipt-key-revocations/{FIRST_KID}.json"))
        .unwrap();
    assert_eq!(
        String::from_utf8(object).unwrap(),
        format!(
            r#"{{"accipiter_revoked_from":"2026-11-28T10:00:00.000000Z","kid":"{FIRST_KID}"}}"#
        )
    );
    let keys: Value = serde_json::from_str(&block_on(receipt_key_set(&store)).unwrap()).unwrap();
    assert_eq!(
        keys["keys"][0]["accipiter_revoked_from"],
        "2026-11-28T10:00:00.000000Z"
    );
}

#[test]
fn rcp_6_3a_a_jwks_document_verifies_without_the_durable_place() {
    let store = Shared::default();
    let receipt = signed(FIRST_SEED, &store, COMPUTED_AT, inputs());
    let document = block_on(receipt_key_set(&store)).unwrap();
    let keys = PublishedKeys::from_jwks(document.as_bytes()).unwrap();
    let compact = CompactReceipt::parse(receipt.as_str()).unwrap();
    let verified = verify_receipt(&compact, &keys).unwrap();
    assert_eq!(verified.kid, FIRST_KID);
    assert_eq!(verified.standing, KeyStanding::InForce);
    assert_eq!(verified.receipt.receipt_id.as_str(), common::REQUEST_ID);
    for broken in [
        &b"{}"[..],
        b"[]",
        b"{\"keys\":[{\"kty\":\"RSA\"}]}",
        b"not json",
    ] {
        assert_eq!(PublishedKeys::from_jwks(broken), None);
    }
    assert!(PublishedKeys::from_jwks(br#"{"keys":[]}"#).is_some());
}

#[test]
fn rcp_6_2a_a_failure_of_the_place_is_not_an_answer() {
    let store = Shared::default();
    let receipt = signed(FIRST_SEED, &store, COMPUTED_AT, inputs());
    store
        .0
        .down
        .store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(
        verify(&store, COMPUTED_AT, receipt.as_str()),
        Err(VerifyFailure::Storage(
            accipiter_ports::StoreError::Unavailable
        ))
    );
}
