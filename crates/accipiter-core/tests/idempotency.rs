//! Requests sent again with the same idempotency key (REC-10).

#![cfg(test)]

mod query_support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_contracts::codes::ErrorCode;
use accipiter_core::{ResultItem, ResultStream};
use accipiter_ports::{ExecutionFailure, Identity, KeyStage, Subject};
use query_support::{
    Behavior, Harness, MemoryKeys, batches, drain, error_code, identity, query_body, receipt,
    request,
};

const KEY: &str = r#", "idempotency_key": "report-7""#;

fn replica(keys: &Arc<MemoryKeys>) -> Harness {
    Harness::new().with_keys(keys)
}

fn gated() -> Behavior {
    Behavior::Gated(vec![vec![1]], vec![vec![2]], None)
}

/// The code that refuses `body` of `caller`.
fn refused(harness: &Harness, caller: &Identity, body: &str) -> String {
    let (received, body) = (harness.receive(), request(body));
    let refused = harness.path.query(&received, caller, &body);
    let refused = harness.runtime.block_on(refused).unwrap_err();
    refused.code.as_str().to_owned()
}

fn drained(harness: &Harness, streams: Vec<ResultStream>) -> Vec<Vec<ResultItem>> {
    harness.runtime.block_on(async {
        let mut results = Vec::new();
        for stream in streams {
            results.push(drain(stream).await);
        }
        results
    })
}

// Covers: behavior/request-path.md#19
#[test]
fn rec_10_3_a_retry_shares_the_execution_even_of_a_plan_without_versions() {
    let harness = replica(&Arc::default());
    harness.executor.set(gated());
    let first = harness.start(&query_body(KEY));
    harness.until(|| harness.executor.executions() == 1);
    let second = harness.start(&query_body(KEY));
    harness.pause(Duration::from_millis(20));
    harness.executor.open_gate();
    let results = drained(&harness, vec![first, second]);
    assert_eq!(harness.executor.executions(), 1);
    for items in &results {
        assert_eq!(batches(items).len(), 2);
    }
    assert_ne!(
        receipt(&results[0]),
        receipt(&results[1]),
        "each has its own"
    );
    harness.settle();
}

#[test]
fn rec_10_3a_a_retry_runs_over_what_the_first_pinned() {
    let harness = replica(&Arc::default());
    harness.executor.set(gated());
    let first = harness.start(&query_body(KEY));
    harness.until(|| harness.executor.executions() == 1);
    *harness.models.0.lock().unwrap() =
        accipiter_ports::ActiveModelState::Active(query_support::model('c'));
    harness.clock.advance(Duration::from_secs(5));
    let second = harness.start(&query_body(KEY));
    harness.executor.open_gate();
    drained(&harness, vec![first, second]);
    let seen = harness.compiler.seen.lock().unwrap().clone();
    assert_eq!(seen[1].model, seen[0].model);
    assert_eq!(seen[1].reference_time, seen[0].reference_time);
}

#[test]
fn rec_10_3a_a_plan_of_other_permissions_is_not_shared() {
    let harness = replica(&Arc::default());
    harness.executor.set(gated());
    let first = harness.start(&query_body(KEY));
    harness.until(|| harness.executor.executions() == 1);
    *harness.compiler.cache_key.lock().unwrap() = Some("c".repeat(64));
    let second = harness.start(&query_body(KEY));
    harness.until(|| harness.executor.executions() == 2);
    harness.executor.open_gate();
    drained(&harness, vec![first, second]);
}

// Covers: behavior/request-path.md#20
#[test]
fn rec_10_4_a_key_with_other_content_conflicts() {
    let keys = Arc::new(MemoryKeys::default());
    let (harness, other) = (replica(&keys), replica(&keys));
    harness.executor.set(gated());
    let first = harness.start(&query_body(KEY));
    let changed = query_body(r#", "idempotency_key": "report-7", "time_zone": "UTC""#);
    for replica in [&harness, &other] {
        let code = refused(replica, &identity(), &changed);
        assert_eq!(code, "ACC_REC_IDEMPOTENCY_CONFLICT");
    }
    harness.executor.open_gate();
    drained(&harness, vec![first]);
}

#[test]
fn rec_10_5_the_default_values_are_the_same_content() {
    let harness = replica(&Arc::default());
    harness.executor.set(gated());
    let first = harness.start(&query_body(KEY));
    let explicit = r#", "idempotency_key": "report-7", "result_format": "arrow",
        "allow_background": false, "time_zone": "Europe/Madrid""#;
    let second = harness.start(&query_body(explicit));
    harness.executor.open_gate();
    assert_eq!(drained(&harness, vec![first, second]).len(), 2);
}

// Covers: behavior/request-path.md#21
#[test]
fn rec_10_2_a_key_belongs_to_its_user() {
    let harness = replica(&Arc::default());
    harness.executor.set(gated());
    let first = harness.start(&query_body(KEY));
    let bob = Identity {
        subject: Subject::new("bob".to_owned()).unwrap(),
        ..identity()
    };
    let (received, body) = (
        harness.receive(),
        request(&query_body(
            r#", "idempotency_key": "report-7", "time_zone": "UTC""#,
        )),
    );
    let second = harness.path.query(&received, &bob, &body);
    let second = harness.runtime.block_on(second).unwrap();
    harness.executor.open_gate();
    drained(&harness, vec![first, second]);
}

#[test]
fn rec_10_3a_another_replica_waits_until_the_first_ends_and_goes_on() {
    let keys = Arc::new(MemoryKeys::default());
    let (one, two) = (replica(&keys), replica(&keys));
    one.executor.set(gated());
    let first = one.start(&query_body(KEY));
    let (received, caller, body) = (two.receive(), identity(), request(&query_body(KEY)));
    let waited = two.runtime.block_on(async {
        let started = two.path.query(&received, &caller, &body);
        tokio::time::timeout(Duration::from_millis(100), started).await
    });
    assert!(waited.is_err(), "it waits");
    assert_eq!(two.compiler.calls(), 0);
    one.executor.open_gate();
    drained(&one, vec![first]);
    one.until(|| keys.holder().unwrap().stage == KeyStage::Ended);
    let second = two.start(&query_body(KEY));
    drained(&two, vec![second]);
    assert_eq!(two.executor.executions(), 1);
}

#[test]
fn rec_10_3a_another_replica_waits_no_longer_than_its_timeout() {
    let keys = Arc::new(MemoryKeys::default());
    let (one, two) = (replica(&keys), replica(&keys));
    one.executor.set(gated());
    let _first = one.start(&query_body(KEY));
    let clock = Arc::clone(&two.clock);
    two.runtime.spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        clock.advance(Duration::from_secs(10));
    });
    let second = two.start(&query_body(KEY));
    drained(&two, vec![second]);
    assert_eq!(two.executor.executions(), 1);
    one.executor.open_gate();
}

#[test]
fn rec_10_3a_a_request_that_failed_frees_its_key() {
    let keys = Arc::new(MemoryKeys::default());
    let harness = replica(&keys);
    let failure = ExecutionFailure::Accipiter(ErrorCode::ExdSourceUnavailable);
    harness.executor.set(Behavior::Fail(vec![], failure));
    let (_, items) = harness.run(&query_body(KEY));
    assert!(error_code(&items.unwrap()).is_some());
    harness.until(|| keys.holder().is_none());
    let changed = query_body(r#", "idempotency_key": "report-7", "time_zone": "UTC""#);
    harness.executor.set(Behavior::Rows(vec![vec![1]]));
    let (_, items) = harness.run(&changed);
    assert!(receipt(&items.unwrap()).is_some());
}

#[test]
fn rec_10_3b_without_its_store_a_request_with_a_key_does_not_run() {
    let keys = Arc::new(MemoryKeys::default());
    keys.unavailable.store(true, Ordering::SeqCst);
    let harness = replica(&keys);
    let code = refused(&harness, &identity(), &query_body(KEY));
    assert_eq!(code, "ACC_OPS_STORAGE_UNAVAILABLE");
    let (_, without) = harness.run(&query_body(""));
    assert!(receipt(&without.unwrap()).is_some());
}
