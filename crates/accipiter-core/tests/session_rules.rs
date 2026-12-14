//! What a session does not pin, and what a session in the past states, through the data request
//! path with test implementations of the interfaces (SES-1.1, SES-1.2, SES-1.4, SES-4.3).

#![cfg(test)]

mod query_support;

use std::collections::{BTreeMap, BTreeSet};

use accipiter_core::ResultItem;
use accipiter_ports::{Identity, ReceiptFacts, Subject};
use query_support::{
    Harness, NEWER_MANIFEST, PINNED_MANIFEST, PINNED_REFERENCE_TIME, PINNED_TIME_ZONE, drain,
    identity, publication_of, query_body, receipt, request,
};

/// The ticket every request of these tests presents.
const TICKET: &str = "eyJhbGciOiJFZERTQSJ9.e30.c2lnbmF0dXJl";

fn with_ticket() -> String {
    query_body(&format!(r#", "session": "{TICKET}""#))
}

/// Runs a query that presents [`TICKET`] for the token of `identity`.
fn run_as(harness: &Harness, identity: &Identity) -> Vec<ResultItem> {
    let received = harness.receive();
    let items = harness.runtime.block_on(async {
        let stream = harness
            .path
            .query(&received, identity, &request(&with_ticket()))
            .await
            .unwrap();
        drain(stream).await
    });
    harness.settle();
    items
}

fn issued(harness: &Harness) -> Vec<ReceiptFacts> {
    harness.receipts.issued.lock().unwrap().clone()
}

#[test]
fn ses_1_2_identity_roles_and_attributes_come_from_each_request_s_token() {
    let harness = Harness::new();
    let first = identity();
    let second = Identity {
        subject: Subject::new("bruno".to_owned()).unwrap(),
        roles: BTreeSet::from(["auditor".to_owned()]),
        attributes: BTreeMap::from([("region".to_owned(), serde_json::json!("south"))]),
        ..identity()
    };
    run_as(&harness, &first);
    run_as(&harness, &second);
    let seen = harness.compiler.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].subject, first.menura_subject());
    assert_eq!(seen[0].roles, first.roles);
    assert_eq!(seen[1].subject, second.menura_subject());
    assert_eq!(seen[1].roles, second.roles);
    assert_ne!(seen[0].subject, seen[1].subject);
    for observed in &seen {
        assert_eq!(observed.manifest, PINNED_MANIFEST);
        assert_eq!(observed.reference_time, PINNED_REFERENCE_TIME);
        assert_eq!(observed.time_zone, PINNED_TIME_ZONE);
    }
}

#[test]
fn ses_1_1_ses_1_4_requests_with_the_ticket_keep_its_values_and_its_one_publication() {
    let harness = Harness::new();
    run_as(&harness, &identity());
    harness
        .publication
        .adopt(publication_of(NEWER_MANIFEST, Vec::new()));
    run_as(&harness, &identity());
    let seen = harness.compiler.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    for observed in &seen {
        assert_eq!(observed.model, "b".repeat(64));
        assert_eq!(observed.manifest, PINNED_MANIFEST);
        assert_eq!(observed.reference_time, PINNED_REFERENCE_TIME);
        assert_eq!(observed.time_zone, PINNED_TIME_ZONE);
    }
    assert_eq!(
        *harness.executor.manifests.lock().unwrap(),
        [PINNED_MANIFEST, PINNED_MANIFEST]
    );
    for facts in issued(&harness) {
        assert_eq!(facts.manifest_id.as_str(), PINNED_MANIFEST);
    }
}

#[test]
fn ses_4_3_the_receipt_of_a_request_in_a_session_in_the_past_states_it() {
    let harness = Harness::new();
    let items = run_as(&harness, &identity());
    assert!(receipt(&items).is_some());
    let facts = issued(&harness).remove(0);
    assert!(facts.past_session);
    assert_eq!(facts.model.as_str(), "b".repeat(64));
    harness
        .sessions
        .pinned
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .past = false;
    run_as(&harness, &identity());
    assert!(!issued(&harness)[1].past_session);
}
