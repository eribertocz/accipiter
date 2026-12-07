//! The document of the receipt keys, which the core takes from the receipt component for the
//! doors (RCP-4.3): without a token and without an adopted publication (IDN-1.1, API-9.2a).

#![cfg(test)]

mod query_support;

use std::sync::atomic::Ordering;

use accipiter_core::KeySetFailure;
use accipiter_ports::{PublicationState, StoreError};
use query_support::{Harness, KEY_SET};

#[test]
fn rcp_4_3_the_core_answers_the_document_of_the_receipt_component() {
    let harness = Harness::new();
    let document = harness.runtime.block_on(harness.path.receipt_keys());
    assert_eq!(document.as_deref(), Ok(KEY_SET));
    assert_eq!(harness.audit.events().len(), 0);
}

#[test]
fn rcp_4_3_without_an_adopted_publication_the_document_is_still_answered() {
    let harness = Harness::with_publication(PublicationState::None);
    let document = harness.runtime.block_on(harness.path.receipt_keys());
    assert_eq!(document.as_deref(), Ok(KEY_SET));
}

#[test]
fn rcp_4_3_a_failure_of_the_durable_place_keeps_its_code() {
    let harness = Harness::new();
    harness
        .receipts
        .keys_unavailable
        .store(true, Ordering::SeqCst);
    let failure = harness
        .runtime
        .block_on(harness.path.receipt_keys())
        .unwrap_err();
    assert_eq!(failure, KeySetFailure::Storage(StoreError::Unavailable));
    assert_eq!(failure.code().text(), "ACC_OPS_STORAGE_UNAVAILABLE");
}
