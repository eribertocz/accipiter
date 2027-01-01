//! LIM-7: a client that does not take its result in time never holds the execution, and one that
//! takes nothing is cancelled by `limit`.

#![cfg(test)]

mod query_support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_core::{ClientLimits, ResultItem, ResultStream};
use accipiter_ports::{AuditEvent, CancelledBy, Status, StoreError};
use query_support::*;

/// More batches than wait in memory between the executor and the door.
const MANY: usize = 40;

/// [`MANY`] batches of one row, each with its place.
fn many() -> Behavior {
    let last = i64::try_from(MANY).unwrap();
    Behavior::Rows((0..last).map(|value| vec![value]).collect())
}

/// The places of the batches of `items`.
fn places(items: &[ResultItem]) -> Vec<i64> {
    batches(items)
        .iter()
        .flat_map(|batch| {
            let column = batch.column(0).as_any();
            let column = column.downcast_ref::<arrow::array::Int64Array>().unwrap();
            column.values().to_vec()
        })
        .collect()
}

fn end_status(harness: &Harness) -> Option<Status> {
    end_outcome(&harness.audit.events()).map(|end| end.status.clone())
}

fn executor_ended(harness: &Harness) -> bool {
    harness.limits.turns.ended.lock().unwrap().len() == 1
}

/// A replica with spools that delivers `behavior` to a client that took nothing yet.
fn started(behavior: Behavior) -> (Harness, std::sync::Arc<TestSpools>, ResultStream) {
    let (harness, spools) = Harness::new().with_spools();
    harness.executor.set(behavior);
    let stream = harness.start(&query_body(""));
    (harness, spools, stream)
}

// Covers: behavior/limits/lanes-and-fairness.md#12
#[test]
fn lim_7_1_a_client_that_takes_nothing_does_not_hold_the_execution_and_loses_no_batch() {
    let (harness, spools, stream) = started(many());
    harness.until(|| executor_ended(&harness));
    assert_eq!(spools.opened.load(Ordering::SeqCst), 1);
    assert_eq!(end_status(&harness), None, "its client still reads");
    let items = harness.runtime.block_on(drain(stream));
    harness.settle();
    let last = i64::try_from(MANY).unwrap();
    assert_eq!(places(&items), (0..last).collect::<Vec<_>>());
    assert!(receipt(&items).is_some());
    assert_eq!(end_status(&harness), Some(Status::Ok));
    assert_eq!(spools.deleted.load(Ordering::SeqCst), 1);
}

#[test]
fn lim_7_1_a_client_that_keeps_up_opens_no_spool() {
    let (mut harness, spools) = Harness::new().with_spools();
    // Whatever the computer takes, no pause of this client is out of time.
    let limits = ClientLimits {
        grace: Duration::from_hours(1),
        ..ClientLimits::default()
    };
    harness = harness.rewired(|path| path.with_client_limits(limits));
    harness.executor.set(many());
    let (_, items) = harness.run(&query_body(""));
    assert_eq!(batches(&items.unwrap()).len(), MANY);
    assert_eq!(spools.opened.load(Ordering::SeqCst), 0);
}

#[test]
fn lim_7_1_a_json_result_never_uses_a_spool() {
    let (harness, spools) = Harness::new().with_spools();
    harness.executor.set(many());
    let body = query_body(r#", "result_format": "json""#);
    let stream = harness.start(&body);
    harness.until(|| executor_ended(&harness));
    std::thread::sleep(Duration::from_millis(400));
    let items = harness.runtime.block_on(drain(stream));
    assert_eq!(batches(&items).len(), MANY);
    assert_eq!(spools.opened.load(Ordering::SeqCst), 0);
}

#[test]
fn lim_7_2a_a_spool_that_cannot_be_written_ends_the_request_with_the_code_of_the_place() {
    let failures = [
        (StoreError::Full, "ACC_OPS_STORAGE_FULL"),
        (StoreError::Unavailable, "ACC_OPS_STORAGE_UNAVAILABLE"),
    ];
    for (failure, code) in failures {
        let (harness, spools) = Harness::new().with_spools();
        *spools.failure.lock().unwrap() = Some((3, failure));
        harness.executor.set(many());
        let stream = harness.start(&query_body(""));
        harness.until(|| end_status(&harness).is_some());
        let expected = Status::Error { code: code.into() };
        assert_eq!(end_status(&harness), Some(expected));
        assert!(executor_ended(&harness), "nothing holds the process");
        assert_eq!(spools.deleted.load(Ordering::SeqCst), 1);
        let items = harness.runtime.block_on(drain(stream));
        assert_eq!(error_code(&items).as_deref(), Some(code));
        assert!(receipt(&items).is_none());
    }
}

fn cancelled(by: CancelledBy, code: &'static str) -> Status {
    Status::Cancelled {
        code: code.into(),
        by,
    }
}

// Covers: behavior/limits/lanes-and-fairness.md#13
#[test]
fn lim_7_3_a_slow_client_is_cancelled_by_limit_and_its_spool_is_deleted() {
    let (harness, spools, stream) = started(many());
    harness.until(|| executor_ended(&harness));
    stream.cancel_slow_client();
    harness.runtime.block_on(stream.failed());
    harness.settle();
    let expected = cancelled(CancelledBy::Limit, "ACC_LIM_SLOW_CLIENT");
    assert_eq!(end_status(&harness), Some(expected));
    assert_eq!(spools.deleted.load(Ordering::SeqCst), 1);
    assert_eq!(harness.limits.released.load(Ordering::SeqCst), 1);
    let items = harness.runtime.block_on(drain(stream));
    assert_eq!(error_code(&items).as_deref(), Some("ACC_LIM_SLOW_CLIENT"));
}

#[test]
fn lim_7_3_the_first_who_cancels_is_the_one_recorded() {
    let (harness, _spools, stream) = started(Behavior::UntilCancelled);
    stream.cancel_slow_client();
    drop(stream);
    harness.settle();
    let expected = cancelled(CancelledBy::Limit, "ACC_LIM_SLOW_CLIENT");
    assert_eq!(end_status(&harness), Some(expected));
}

#[test]
fn lim_8_3_a_client_that_leaves_deletes_its_spool() {
    let (harness, spools, stream) = started(many());
    harness.until(|| executor_ended(&harness));
    drop(stream);
    harness.settle();
    let expected = cancelled(CancelledBy::Client, "ACC_REC_CANCELLED");
    assert_eq!(end_status(&harness), Some(expected));
    assert_eq!(spools.deleted.load(Ordering::SeqCst), 1);
}

#[test]
fn lim_7_3_a_result_is_complete_only_once_its_client_took_all_of_it() {
    let (harness, _spools, mut stream) = started(Behavior::Rows(vec![vec![1], vec![2]]));
    let first = harness
        .runtime
        .block_on(async { [stream.next_ahead().await, stream.next_ahead().await] });
    assert!(
        first
            .iter()
            .all(|item| matches!(item, Some(ResultItem::Batch(_))))
    );
    std::thread::sleep(Duration::from_millis(50));
    harness.runtime.block_on(async {
        let waited = tokio::time::timeout(Duration::from_millis(50), stream.next_ahead());
        assert!(waited.await.is_err(), "the client still takes the batches");
        assert_eq!(end_status(&harness), None);
        stream.all_taken();
        let last = stream.next_ahead().await;
        assert!(matches!(last, Some(ResultItem::Receipt(_))));
    });
    assert!(matches!(
        harness.audit.events().last(),
        Some(AuditEvent::RequestEnd(_))
    ));
}

#[test]
fn lim_7_3_a_stored_result_that_its_client_does_not_take_is_cancelled_too() {
    let harness = Harness::versioned();
    harness.run(&query_body("")).1.unwrap();
    let mut stream = harness.start(&query_body(""));
    let first = harness.runtime.block_on(stream.next_ahead());
    assert!(matches!(first, Some(ResultItem::Batch(_))));
    stream.cancel_slow_client();
    harness.settle();
    assert_eq!(harness.executor.executions(), 1);
    let events = harness.audit.events();
    let Some(AuditEvent::RequestEnd(end)) = events.last() else {
        panic!("{events:?}");
    };
    let expected = cancelled(CancelledBy::Limit, "ACC_LIM_SLOW_CLIENT");
    assert_eq!(end.status, expected);
}
