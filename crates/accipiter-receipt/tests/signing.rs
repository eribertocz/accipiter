//! RCP-1.5 and RCP-4: the signature of a receipt, the history of its keys and their JWKS.

#![cfg(test)]

mod common;

use std::sync::atomic::Ordering;

use accipiter_contracts::canonical::to_canonical_json;
use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::{KeySetFailure, ObjectForm, ObjectKey, ReceiptIssuer, StoreError};
use accipiter_receipt::{
    KeyRejected, ReceiptComponent, ReceiptError, ReceiptKey, ReceiptSigner, receipt_key_form,
    receipt_key_set, user_receipt,
};
use common::{
    COMPUTED_AT, FIRST_KID, FIRST_SEED, FIRST_X, SECOND_SEED, Shared, block_on, clock, inputs, key,
    open, pkcs8,
};
use serde_json::{Value, json};

const FIRST_SIGNS_FROM: &str = "2026-11-28T12:00:03.120000Z";

fn signer(
    seed: &str,
    store: &Shared,
    now: i128,
) -> ReceiptSigner<Shared, accipiter_ports::TestClock> {
    ReceiptSigner::new(key(seed), store.clone(), clock(now))
}

fn key_set(store: &Shared) -> Value {
    serde_json::from_str(&block_on(receipt_key_set(store)).unwrap()).unwrap()
}

#[test]
fn rcp_4_1_the_receipt_is_a_compact_jws_over_its_canonical_form() {
    let store = Shared::default();
    let receipt = user_receipt(inputs()).unwrap();
    let signed = block_on(signer(FIRST_SEED, &store, COMPUTED_AT).sign(&receipt)).unwrap();
    let (header, payload, bytes) = open(&signed, FIRST_X);
    assert_eq!(
        header,
        json!({"alg": "EdDSA", "typ": "accipiter-receipt+jws", "kid": FIRST_KID})
    );
    assert_eq!(bytes, to_canonical_json(&receipt).unwrap().into_bytes());
    assert_eq!(payload["receipt_id"], common::REQUEST_ID);
}

#[test]
fn rcp_4_1_the_same_receipt_and_key_give_the_same_bytes() {
    let store = Shared::default();
    let receipt = user_receipt(inputs()).unwrap();
    let same = signer(FIRST_SEED, &store, COMPUTED_AT);
    let first = block_on(same.sign(&receipt)).unwrap();
    let second = block_on(same.sign(&receipt)).unwrap();
    assert_eq!(first.as_str(), second.as_str());
}

#[test]
fn rcp_1_5_the_key_is_read_from_pkcs8_and_never_shown() {
    let key = ReceiptKey::from_pkcs8(&pkcs8(FIRST_SEED)).unwrap();
    assert_eq!(key.x(), FIRST_X);
    let shown = format!("{key:?}");
    assert!(
        !shown.contains(FIRST_SEED) && !shown.contains("9d61"),
        "{shown}"
    );
    let mut broken = pkcs8(FIRST_SEED);
    broken[0] = 0x31;
    assert_eq!(ReceiptKey::from_pkcs8(&broken).unwrap_err(), KeyRejected);
    assert_eq!(ReceiptKey::from_pkcs8(&[]).unwrap_err(), KeyRejected);
}

#[test]
fn rcp_4_2_the_key_signs_only_receipts() {
    let store = Shared::default();
    let signed =
        block_on(signer(FIRST_SEED, &store, COMPUTED_AT).sign(&user_receipt(inputs()).unwrap()))
            .unwrap();
    let (header, payload, _) = open(&signed, FIRST_X);
    assert_eq!(header["typ"], "accipiter-receipt+jws");
    assert_eq!(payload["contract"], "accipiter.receipt");
}

#[test]
fn rcp_4_3_the_key_is_recorded_once_before_its_first_receipt() {
    let store = Shared::default();
    let first = signer(FIRST_SEED, &store, COMPUTED_AT);
    assert_eq!(store.0.keys(), Vec::<String>::new());
    block_on(first.sign(&user_receipt(inputs()).unwrap())).unwrap();
    let object = format!("receipt-keys/{FIRST_KID}.json");
    assert_eq!(store.0.keys(), std::slice::from_ref(&object));
    let expected = format!(
        r#"{{"accipiter_signs_from":"{FIRST_SIGNS_FROM}","kid":"{FIRST_KID}","x":"{FIRST_X}"}}"#
    );
    assert_eq!(store.0.object(&object).unwrap(), expected.as_bytes());

    let restarted = signer(FIRST_SEED, &store, COMPUTED_AT + 5_000_000_000);
    block_on(restarted.sign(&user_receipt(inputs()).unwrap())).unwrap();
    assert_eq!(store.0.object(&object).unwrap(), expected.as_bytes());
}

#[test]
fn rcp_4_3_the_jwks_lists_each_key_with_its_members() {
    let store = Shared::default();
    block_on(signer(FIRST_SEED, &store, COMPUTED_AT).sign(&user_receipt(inputs()).unwrap()))
        .unwrap();
    assert_eq!(
        key_set(&store),
        json!({"keys": [{
            "kty": "OKP",
            "crv": "Ed25519",
            "x": FIRST_X,
            "use": "sig",
            "alg": "EdDSA",
            "kid": FIRST_KID,
            "accipiter_signs_from": FIRST_SIGNS_FROM
        }]})
    );
}

#[test]
fn rcp_4_3_keys_are_newest_first_and_each_ends_where_the_next_begins() {
    let store = Shared::default();
    let receipt = user_receipt(inputs()).unwrap();
    let later = COMPUTED_AT + 86_400_000_000_000;
    let second = signer(SECOND_SEED, &store, later);
    block_on(signer(FIRST_SEED, &store, COMPUTED_AT).sign(&receipt)).unwrap();
    block_on(second.sign(&receipt)).unwrap();
    let keys = key_set(&store)["keys"].clone();
    assert_eq!(keys.as_array().unwrap().len(), 2);
    assert_eq!(keys[0]["kid"], second.kid());
    assert_eq!(
        keys[0]["accipiter_signs_from"],
        "2026-11-29T12:00:03.120000Z"
    );
    assert!(keys[0].get("accipiter_signs_until").is_none());
    assert_eq!(keys[1]["kid"], FIRST_KID);
    assert_eq!(keys[1]["accipiter_signs_from"], FIRST_SIGNS_FROM);
    assert_eq!(
        keys[1]["accipiter_signs_until"],
        "2026-11-29T12:00:03.120000Z"
    );
    assert_eq!(
        block_on(second.key_set()).unwrap(),
        block_on(receipt_key_set(&store)).unwrap()
    );
}

#[test]
fn rcp_4_3_an_object_that_is_not_a_record_of_its_key_fails_the_document() {
    let store = Shared::default();
    block_on(signer(FIRST_SEED, &store, COMPUTED_AT).sign(&user_receipt(inputs()).unwrap()))
        .unwrap();
    let wrong = accipiter_ports::ObjectKey::new("receipt-keys/other.json").unwrap();
    let bytes = store
        .0
        .object(&format!("receipt-keys/{FIRST_KID}.json"))
        .unwrap();
    store.0.objects.lock().unwrap().insert(wrong, bytes);
    assert_eq!(
        block_on(receipt_key_set(&store)).unwrap_err(),
        ReceiptError::Internal
    );
}

#[test]
fn rcp_4_3_the_component_publishes_the_keys() {
    let store = Shared::default();
    block_on(signer(FIRST_SEED, &store, COMPUTED_AT).sign(&user_receipt(inputs()).unwrap()))
        .unwrap();
    let component = ReceiptComponent::new(signer(FIRST_SEED, &store, COMPUTED_AT));
    let expected = block_on(receipt_key_set(&store)).unwrap();
    assert_eq!(block_on(component.key_set()), Ok(expected));
    assert_eq!(key_set(&store)["keys"][0]["kid"], FIRST_KID);
}

#[test]
fn rcp_4_3_a_failure_of_the_place_keeps_its_code_through_the_interface() {
    let store = Shared::default();
    store.0.down.store(true, Ordering::SeqCst);
    let component = ReceiptComponent::new(signer(FIRST_SEED, &store, COMPUTED_AT));
    let failure = block_on(component.key_set()).unwrap_err();
    assert_eq!(failure, KeySetFailure::Storage(StoreError::Unavailable));
    assert_eq!(failure.code(), ErrorCode::OpsStorageUnavailable);
    assert_eq!(
        KeySetFailure::from(ReceiptError::Internal).code(),
        ErrorCode::Internal
    );
}

#[test]
fn rcp_4_4_a_key_that_signed_stays_in_the_list_and_still_verifies() {
    let store = Shared::default();
    let receipt = user_receipt(inputs()).unwrap();
    let old = block_on(signer(FIRST_SEED, &store, COMPUTED_AT).sign(&receipt)).unwrap();
    for (index, seed) in [SECOND_SEED, FIRST_SEED].into_iter().enumerate() {
        let now = COMPUTED_AT + (i128::try_from(index).unwrap() + 1) * 1_000_000_000;
        block_on(signer(seed, &store, now).sign(&receipt)).unwrap();
        let keys = key_set(&store)["keys"].clone();
        let published = keys
            .as_array()
            .unwrap()
            .iter()
            .find(|key| key["kid"] == FIRST_KID)
            .expect("the first key is still published");
        open(&old, published["x"].as_str().unwrap());
    }
}

#[test]
fn rcp_4_7_without_its_record_the_key_signs_nothing() {
    let store = Shared::default();
    let unrecorded = signer(FIRST_SEED, &store, COMPUTED_AT);
    let receipt = user_receipt(inputs()).unwrap();
    store.0.down.store(true, Ordering::SeqCst);
    let error = block_on(unrecorded.sign(&receipt)).unwrap_err();
    assert_eq!(error, ReceiptError::SigningUnavailable);
    assert_eq!(error.code(), ErrorCode::RcpSigningUnavailable);
    assert_eq!(
        block_on(receipt_key_set(&store)).unwrap_err().code(),
        ErrorCode::OpsStorageUnavailable
    );
    store.0.down.store(false, Ordering::SeqCst);
    assert_eq!(store.0.keys(), Vec::<String>::new());
    let signed = block_on(unrecorded.sign(&receipt)).unwrap();
    open(&signed, FIRST_X);
}

#[test]
fn adm_10_9_a_key_of_the_history_has_its_form_and_a_changed_one_has_not() {
    let store = Shared::default();
    let receipt = user_receipt(inputs()).unwrap();
    block_on(signer(FIRST_SEED, &store, COMPUTED_AT).sign(&receipt)).unwrap();
    let objects = store.0.objects.lock().unwrap();
    let (key, content) = objects.iter().next().unwrap();
    assert_eq!(receipt_key_form(key, content), ObjectForm::Valid);
    assert_eq!(receipt_key_form(key, b"{}"), ObjectForm::Invalid);
    let renamed = ObjectKey::new("receipt-keys/other.json").unwrap();
    assert_eq!(receipt_key_form(&renamed, content), ObjectForm::Invalid);
    let other = ObjectKey::new("receipts/other").unwrap();
    assert_eq!(receipt_key_form(&other, content), ObjectForm::Undefined);
}
