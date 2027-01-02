//! The receipts of the `arrow` format, kept and read back through the core (API-4.2, ERR-1.7).

#![cfg(test)]

mod query_support;

use std::sync::atomic::Ordering;

use accipiter_contracts::SignedReceipt;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_core::Subject;
use query_support::{Harness, identity};

fn receipt() -> SignedReceipt {
    SignedReceipt::try_from("a.b.c".to_owned()).unwrap()
}

#[test]
fn api_4_2_a_kept_receipt_is_read_by_the_identity_that_made_the_request() {
    let harness = Harness::new();
    let made = harness.receive();
    let reading = harness.receive();
    let owner = identity();
    let found = harness.runtime.block_on(async {
        harness
            .path
            .keep_receipt(made.request_id, &owner, &receipt())
            .await
            .unwrap();
        harness
            .path
            .kept_receipt(reading.request_id, &owner, &made.request_id.to_string())
            .await
    });
    assert_eq!(found.unwrap(), receipt());
}

#[test]
fn err_1_7_another_identity_an_unknown_and_a_malformed_identifier_get_the_same_error() {
    let harness = Harness::new();
    let made = harness.receive();
    let reading = harness.receive();
    let mut other = identity();
    other.subject = Subject::new("bob".to_owned()).unwrap();
    let unknown = harness.receive().request_id.to_string();
    let errors = harness.runtime.block_on(async {
        harness
            .path
            .keep_receipt(made.request_id, &identity(), &receipt())
            .await
            .unwrap();
        let mut errors = Vec::new();
        for (who, requested) in [
            (&other, made.request_id.to_string()),
            (&identity(), unknown),
            (&identity(), "not-an-id".to_owned()),
        ] {
            let error = harness
                .path
                .kept_receipt(reading.request_id, who, &requested)
                .await
                .unwrap_err();
            errors.push(error);
        }
        errors
    });
    assert!(errors.iter().all(|error| *error == errors[0]));
    assert_eq!(errors[0].code.as_str(), "ACC_RCP_NOT_FOUND");
    assert_eq!(errors[0].request_id, reading.request_id.into());
}

#[test]
fn api_4_2_a_store_that_does_not_keep_the_receipt_gives_its_error() {
    let harness = Harness::new();
    harness.kept.unavailable.store(true, Ordering::SeqCst);
    let made = harness
        .path
        .received(harness.receive().request_id, Door::Api, Purpose::Query);
    let kept = harness.runtime.block_on(harness.path.keep_receipt(
        made.request_id,
        &identity(),
        &receipt(),
    ));
    assert_eq!(
        kept.unwrap_err().code.as_str(),
        "ACC_OPS_STORAGE_UNAVAILABLE"
    );
}

#[test]
fn api_4_2_a_store_that_cannot_be_read_gives_its_error() {
    let harness = Harness::new();
    harness.kept.unavailable.store(true, Ordering::SeqCst);
    let (made, reading, owner) = (harness.receive(), harness.receive(), identity());
    let requested = made.request_id.to_string();
    let read = harness
        .path
        .kept_receipt(reading.request_id, &owner, &requested);
    let refused = harness.runtime.block_on(read).unwrap_err();
    assert_eq!(refused.code.as_str(), "ACC_OPS_STORAGE_UNAVAILABLE");
}
