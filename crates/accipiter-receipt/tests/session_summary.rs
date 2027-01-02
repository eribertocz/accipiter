//! RCP-6.8 and RCP-6.8a: the session summary, signed with the receipt key, over the receipts of
//! one session sorted by `delivered_at`, then by `receipt_id`.

#![cfg(test)]

mod common;

use accipiter_contracts::{RequestId, SignedReceipt, Uuid};
use accipiter_ports::{Pinned, ReceiptIssuer, SessionSummaryFacts};
use accipiter_receipt::{ReceiptComponent, ReceiptSigner, user_receipt};
use common::{
    COMPUTED_AT, DELIVERED_AT, FIRST_KID, FIRST_SEED, FIRST_X, Shared, at, block_on, clock, inputs,
    key, open, text,
};
use serde_json::{Value, json};

const SESSION_ID: &str = "0193a1b0-1111-7222-8333-444455556666";

/// 2026-11-28T12:30:00Z.
const ISSUED_AT: i128 = 1_795_869_000_000_000_000;

/// A receipt that the release program of 0.10.0 signed and kept (RCP-3.4a).
const EARLIER: &str = include_str!("fixtures/receipt-0.10.0/receipt.jws");

fn component(store: &Shared) -> ReceiptComponent<Shared, accipiter_ports::TestClock> {
    ReceiptComponent::new(ReceiptSigner::new(
        key(FIRST_SEED),
        store.clone(),
        clock(ISSUED_AT),
    ))
}

/// The receipt of the request `request_id`, delivered `delivered` nanoseconds after
/// [`DELIVERED_AT`].
fn receipt(store: &Shared, request_id: &str, delivered: i128) -> SignedReceipt {
    let mut inputs = inputs();
    inputs.request_id = RequestId::parse(request_id).unwrap();
    inputs.delivered_at = at(DELIVERED_AT + delivered);
    let signer = ReceiptSigner::new(key(FIRST_SEED), store.clone(), clock(COMPUTED_AT));
    block_on(signer.sign(&user_receipt(inputs).unwrap())).unwrap()
}

fn facts(receipts: Vec<SignedReceipt>) -> SessionSummaryFacts {
    SessionSummaryFacts {
        session_id: text::<Uuid>(SESSION_ID),
        pinned: Pinned {
            model: "mh-4f2a".to_owned(),
            manifest_id: "m-2026-11-28-01".to_owned(),
            reference_time: "2026-11-28T08:00:00.000000-04:00".to_owned(),
            time_zone: "America/La_Paz".to_owned(),
        },
        receipts,
    }
}

fn fingerprint_of(receipt: &SignedReceipt) -> Value {
    open(receipt, FIRST_X).1["result"]["fingerprint"].clone()
}

#[test]
fn rcp_6_8a_the_summary_is_signed_with_the_receipt_key_and_its_type() {
    let store = Shared::default();
    let late = receipt(&store, "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1c", 1_000);
    let early_b = receipt(&store, "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b", 0);
    let early_a = receipt(&store, "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1a", 0);
    let signed = block_on(component(&store).summarize(&facts(vec![
        late.clone(),
        early_b.clone(),
        early_a.clone(),
    ])))
    .unwrap();
    let (header, payload, _) = open(&text(signed.as_str()), FIRST_X);
    assert_eq!(
        header,
        json!({"alg": "EdDSA", "kid": FIRST_KID, "typ": "accipiter-session-summary+jws"})
    );
    let entry = |id: &str, delivered: &str, receipt: &SignedReceipt| json!({"receipt_id": id, "delivered_at": delivered, "fingerprint": fingerprint_of(receipt)});
    assert_eq!(
        payload,
        json!({
            "session_id": SESSION_ID,
            "issued_at": "2026-11-28T12:30:00.000000Z",
            "pinned": {
                "model": "mh-4f2a",
                "manifest_id": "m-2026-11-28-01",
                "reference_time": "2026-11-28T08:00:00.000000-04:00",
                "time_zone": "America/La_Paz",
            },
            "receipts": [
                entry("0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1a", "2026-11-28T12:07:41.002000Z", &early_a),
                entry("0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b", "2026-11-28T12:07:41.002000Z", &early_b),
                entry("0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1c", "2026-11-28T12:07:41.002001Z", &late),
            ],
        })
    );
}

#[test]
fn rcp_3_4a_the_summary_gives_the_fingerprint_of_an_earlier_version_as_it_is() {
    let store = Shared::default();
    let earlier = text::<SignedReceipt>(EARLIER);
    let (_, kept) = EARLIER.split_once('.').unwrap();
    let (kept, _) = kept.split_once('.').unwrap();
    let kept: Value =
        serde_json::from_slice(&accipiter_contracts::base64::decode_url(kept).unwrap()).unwrap();
    let new = receipt(&store, "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b", 0);
    let signed = block_on(component(&store).summarize(&facts(vec![earlier, new.clone()]))).unwrap();
    let (_, payload, _) = open(&text(signed.as_str()), FIRST_X);
    let listed = payload["receipts"].as_array().unwrap();
    let of_earlier = listed
        .iter()
        .find(|entry| entry["receipt_id"] == kept["receipt_id"])
        .unwrap();
    let fingerprint = of_earlier["fingerprint"].as_str().unwrap();
    assert!(fingerprint.starts_with("acc-fp1:"), "{fingerprint}");
    assert_eq!(of_earlier["fingerprint"], kept["result"]["fingerprint"]);
    assert!(
        listed
            .iter()
            .any(|entry| entry["fingerprint"] == fingerprint_of(&new))
    );
}

#[test]
fn rcp_6_8a_a_session_without_receipts_gives_an_empty_list() {
    let store = Shared::default();
    let signed = block_on(component(&store).summarize(&facts(Vec::new()))).unwrap();
    let (_, payload, bytes) = open(&text(signed.as_str()), FIRST_X);
    assert_eq!(payload["receipts"], json!([]));
    let canonical = accipiter_contracts::canonical::canonical_json(&payload).unwrap();
    assert_eq!(bytes, canonical.into_bytes());
}

#[test]
fn rcp_6_8_the_same_facts_and_clock_give_the_same_bytes() {
    let store = Shared::default();
    let receipts = vec![receipt(&store, "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b", 0)];
    let first = block_on(component(&store).summarize(&facts(receipts.clone()))).unwrap();
    let second = block_on(component(&store).summarize(&facts(receipts))).unwrap();
    assert_eq!(first.as_str(), second.as_str());
}
