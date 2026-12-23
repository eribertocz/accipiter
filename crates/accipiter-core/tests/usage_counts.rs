//! Which requests count as use of the metrics and fields (DIS-4.4a), with test implementations of
//! the interfaces.

#![cfg(test)]

mod query_support;

use std::sync::atomic::Ordering;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_ports::{AuditEvent, ExecutionFailure};
use query_support::{Behavior, Harness, drain, identity, query_body, request};

/// Runs one request of `purpose` to its end.
fn run_as(harness: &Harness, purpose: Purpose) {
    let received = harness.path.receive(Door::Api, purpose).unwrap();
    harness.runtime.block_on(async {
        let (identity, request) = (identity(), request(&query_body("")));
        let stream = harness.path.query(&received, &identity, &request).await;
        drain(stream.unwrap()).await
    });
    harness.settle();
}

#[test]
fn dis_4_4a_a_query_that_ended_ok_counts_what_its_record_says_it_asked_for() {
    let harness = Harness::new();
    run_as(&harness, Purpose::Query);
    let asked = harness.audit.events().into_iter().find_map(|event| {
        let AuditEvent::RequestStart(start) = event else {
            return None;
        };
        start.asked.map(|asked| (asked.metrics, asked.dimensions))
    });
    let counted = harness.usage.0.lock().unwrap().clone();
    assert_eq!(counted, [asked.unwrap()]);
}

#[test]
fn dis_4_4a_only_the_purpose_query_counts() {
    let harness = Harness::new();
    run_as(&harness, Purpose::Discover);
    assert_eq!(harness.audit.ends_after_start(), 1);
    assert!(harness.usage.0.lock().unwrap().is_empty());
}

#[test]
fn dis_4_4a_a_query_that_failed_or_was_not_recorded_does_not_count() {
    let harness = Harness::new();
    let failure = ExecutionFailure::Accipiter(ErrorCode::ExdWorkerLost);
    harness.executor.set(Behavior::Fail(Vec::new(), failure));
    run_as(&harness, Purpose::Query);
    harness.audit.unavailable.store(true, Ordering::SeqCst);
    let (_, outcome) = harness.run(&query_body(""));
    assert!(outcome.is_err());
    assert!(harness.usage.0.lock().unwrap().is_empty());
}
