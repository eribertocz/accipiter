//! The `request` records of a request in the profile of 0.3.0 (AUD-3.5b): the start record
//! between stages 6 and 7, who cancelled a cancelled request, and the records of a request
//! retried under SES-7.5.

#![cfg(test)]

mod query_support;

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::{AuditEvent, CancelledBy, ExecutionFailure, RequestEnd, Status};
use query_support::{
    Behavior, Harness, NEWER_MANIFEST, end_outcome, identity, publication_of, query_body, request,
    table,
};

/// The end records of the audit log, in order.
fn ends(harness: &Harness) -> Vec<RequestEnd> {
    harness
        .audit
        .events()
        .into_iter()
        .filter_map(|event| match event {
            AuditEvent::RequestEnd(end) => Some(end),
            _ => None,
        })
        .collect()
}

/// The keys of the stages timed in `end`.
fn stages(end: &RequestEnd) -> BTreeSet<&str> {
    end.timings_ms.keys().map(String::as_str).collect()
}

#[test]
fn aud_3_5b_the_start_record_comes_after_compilation_and_before_execution() {
    let harness = Harness::new();
    let (_, outcome) = harness.run(&query_body(""));
    assert!(outcome.is_ok());
    assert!(
        harness
            .executor
            .started_before_execution
            .load(Ordering::SeqCst)
    );
    let events = harness.audit.events();
    let start = events
        .iter()
        .find_map(|event| match event {
            AuditEvent::RequestStart(start) => Some(start),
            _ => None,
        })
        .unwrap();
    assert!(start.pinned.is_some());
    assert!(
        start.plan.is_some(),
        "the plan of stage 6 is in the start record"
    );
}

#[test]
fn aud_3_5b_the_end_record_of_a_cancelled_request_names_who_cancelled_it() {
    let harness = Harness::new();
    harness.executor.set(Behavior::UntilCancelled);
    let received = harness.receive();
    harness.runtime.block_on(async {
        let stream = harness
            .path
            .query(&received, &identity(), &request(&query_body("")))
            .await
            .unwrap();
        drop(stream);
    });
    harness.settle();
    let events = harness.audit.events();
    assert!(matches!(
        end_outcome(&events).unwrap().status,
        Status::Cancelled {
            by: CancelledBy::Client,
            ..
        }
    ));
}

#[test]
fn aud_3_5b_a_retried_request_has_records_per_attempt_and_the_retry_times_only_its_stages() {
    let harness = Harness::new();
    harness.limits.pace.set(Duration::from_millis(3));
    harness.models.1.set(Duration::from_millis(5));
    harness
        .executor
        .sequence
        .lock()
        .unwrap()
        .push_back(Behavior::Fail(
            Vec::new(),
            ExecutionFailure::Accipiter(ErrorCode::ExdVersionExpired),
        ));
    harness.publication.adopt_after_next_read(publication_of(
        NEWER_MANIFEST,
        vec![table("orders", "sales.orders", Some("t-9"))],
    ));
    let (received, outcome) = harness.run(&query_body(""));
    assert!(outcome.is_ok());
    let ends = ends(&harness);
    assert_eq!(ends.len(), 2);
    for end in &ends {
        assert_eq!(end.context.request_id, received.request_id);
    }
    assert!(stages(&ends[0]).contains("limit"));
    assert_eq!(ends[0].timings_ms.get("pin"), Some(&5));
    let retried = stages(&ends[1]);
    assert!(retried.contains("pin"), "{retried:?}");
    let first = ["receive", "identify", "limit"];
    assert!(
        first.iter().all(|stage| !retried.contains(stage)),
        "{retried:?}"
    );
    assert_eq!(ends[1].timings_ms.get("pin"), Some(&5));
}
