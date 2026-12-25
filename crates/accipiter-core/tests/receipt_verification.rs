//! Verify through the core (RCP-6.2a): the receipt component checks the receipt, and a key
//! revoked after the delivery is in force only when the audit log keeps the start record the
//! receipt names (test case 14 of `levels-and-functions.md`). Nothing is recorded.

#![cfg(test)]

mod query_support;

use std::num::NonZeroU64;

use accipiter_core::{InvalidReceipt, ReceiptVerdict, VerifyFailure, VerifyNotice};
use accipiter_ports::{AuditLink, KeyStanding, ManifestId, ReceiptCheck, ValidReceipt};
use query_support::Harness;

const RECEIPT_ID: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b";

fn link() -> AuditLink {
    AuditLink {
        chain_id: "0193a1b0-1111-7222-8333-444455556666".to_owned(),
        seq: NonZeroU64::new(48_213).unwrap(),
        hash: format!("sha256:{}", "ab".repeat(32)),
    }
}

fn checked(standing: KeyStanding) -> ReceiptCheck {
    ReceiptCheck::Valid(ValidReceipt {
        receipt_id: RECEIPT_ID.to_owned(),
        kid: "kid-1".to_owned(),
        standing,
        audit_link: link(),
        manifest_id: Some(publication_id()),
        notices: vec![VerifyNotice::RepeatUnavailable],
    })
}

/// The publication of the receipt.
fn publication_id() -> ManifestId {
    ManifestId::new(&"d".repeat(32)).unwrap()
}

fn verdict(harness: &Harness, check: ReceiptCheck) -> ReceiptVerdict {
    *harness.receipts.check.lock().unwrap() = Some(check);
    harness
        .runtime
        .block_on(harness.path.verify_receipt("a.b.c"))
        .unwrap()
}

fn in_force(verdict: &ReceiptVerdict) -> bool {
    match verdict {
        ReceiptVerdict::Valid { in_force, .. } => *in_force,
        ReceiptVerdict::Invalid(_) => panic!("not valid"),
    }
}

#[test]
fn rcp_6_2a_a_key_in_force_makes_the_receipt_trustworthy() {
    let harness = Harness::new();
    let verdict = verdict(&harness, checked(KeyStanding::InForce));
    assert_eq!(
        verdict,
        ReceiptVerdict::Valid {
            receipt_id: RECEIPT_ID.to_owned(),
            kid: "kid-1".to_owned(),
            in_force: true,
            notices: vec![VerifyNotice::RepeatUnavailable],
        }
    );
    assert!(verdict.is_trustworthy());
    assert_eq!(harness.audit.events().len(), 0);
}

#[test]
fn rcp_6_2a_test_case_14_a_key_revoked_later_needs_the_kept_start_record() {
    let harness = Harness::new();
    let unbacked = verdict(&harness, checked(KeyStanding::RevokedLater));
    assert!(!in_force(&unbacked));
    assert!(!unbacked.is_trustworthy());
    harness
        .reader
        .kept_starts
        .lock()
        .unwrap()
        .push((RECEIPT_ID.to_owned(), link()));
    let backed = verdict(&harness, checked(KeyStanding::RevokedLater));
    assert!(in_force(&backed));
    assert!(backed.is_trustworthy());
}

#[test]
fn rcp_4_6_a_key_revoked_before_the_delivery_is_never_in_force() {
    let harness = Harness::new();
    harness
        .reader
        .kept_starts
        .lock()
        .unwrap()
        .push((RECEIPT_ID.to_owned(), link()));
    for standing in [KeyStanding::Revoked, KeyStanding::BeforeItSigned] {
        assert!(!in_force(&verdict(&harness, checked(standing))));
    }
}

#[test]
fn rcp_6_2a_an_invalid_receipt_is_an_answer_and_a_malformed_one_an_error() {
    let harness = Harness::new();
    let invalid = verdict(
        &harness,
        ReceiptCheck::Invalid(InvalidReceipt::BadSignature),
    );
    assert_eq!(
        invalid,
        ReceiptVerdict::Invalid(InvalidReceipt::BadSignature)
    );
    assert!(!invalid.is_trustworthy());
    let malformed = harness
        .runtime
        .block_on(harness.path.verify_receipt("malformed"));
    assert_eq!(malformed, Err(VerifyFailure::Malformed));
    assert_eq!(VerifyFailure::Malformed.code().text(), "ACC_RCP_MALFORMED");
}

// Covers: behavior/receipt/levels-and-functions.md#5
#[test]
fn rcp_6_2b_a_receipt_of_a_withdrawn_publication_is_trustworthy_with_its_notice() {
    let harness = Harness::new();
    let other = ManifestId::new(&"e".repeat(32)).unwrap();
    harness.publication.withdraw(other);
    let notices = |verdict: &ReceiptVerdict| match verdict {
        ReceiptVerdict::Valid { notices, .. } => notices.clone(),
        ReceiptVerdict::Invalid(_) => panic!("not valid"),
    };
    let before = verdict(&harness, checked(KeyStanding::InForce));
    assert_eq!(notices(&before), [VerifyNotice::RepeatUnavailable]);
    harness.publication.withdraw(publication_id());
    let after = verdict(&harness, checked(KeyStanding::InForce));
    assert!(after.is_trustworthy());
    let both = [
        VerifyNotice::PublicationWithdrawn,
        VerifyNotice::RepeatUnavailable,
    ];
    assert_eq!(notices(&after), both);
}
