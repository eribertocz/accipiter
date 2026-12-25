//! The turn of a request in the worker processes of its lane, from the side of the request path:
//! when it is asked for, what a request that waits does, and what its end tells (LIM-3, LIM-5,
//! LIM-9).

#![cfg(test)]

mod query_support;

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_contracts::codes::ErrorCode;
use accipiter_core::{RequestState, ResultStream};
use accipiter_ports::{CancelledBy, ExecutionFailure, LimitRejection, SourceAnswer};
use query_support::{Behavior, Harness, batches, error_code, query_body, receipt};

/// A replica whose results can be shared and whose requests wait for their turn.
fn queueing() -> Harness {
    let harness = Harness::versioned();
    harness.limits.turns.queueing.store(true, Ordering::SeqCst);
    harness
}

/// A request that waits in the queue, after `others`.
fn waiting(harness: &Harness, others: usize) -> ResultStream {
    let stream = harness.start(&query_body(""));
    harness.until(|| harness.limits.turns.waiting() == others + 1);
    stream
}

/// The code of the error `stream` ends with, if any, once its end is recorded, whatever the other
/// requests do.
fn ends_with(harness: &Harness, stream: ResultStream) -> Option<String> {
    let request_id = stream.request_id();
    let items = harness.runtime.block_on(query_support::drain(stream));
    harness.until(|| harness.audit.has_ended(request_id));
    error_code(&items)
}

/// What the ended turns told.
fn told(harness: &Harness) -> Vec<SourceAnswer> {
    harness.limits.turns.ended.lock().unwrap().clone()
}

/// The stages the statuses written so far state, in order.
fn stages(harness: &Harness) -> Vec<RequestState> {
    let writes = harness.statuses.writes.lock().unwrap();
    writes.iter().map(|status| status.state.clone()).collect()
}

#[test]
fn lim_3_2_the_turn_is_asked_for_with_the_sources_the_plan_reads() {
    let harness = Harness::versioned();
    let read = ["gold.sales.orders", "gold.sales.items", "sales.orders"];
    let read = BTreeSet::from(read.map(str::to_owned));
    *harness.compiler.tables_read.lock().unwrap() = Some(read);
    harness.run(&query_body("")).1.unwrap();
    let asked = harness.limits.turns.asked.lock().unwrap().clone();
    assert_eq!(
        asked,
        [BTreeSet::from(["gold", "warehouse"].map(str::to_owned))]
    );
    assert_eq!(told(&harness), [SourceAnswer::Answered]);
}

// Covers: behavior/limits/lanes-and-fairness.md#2
// Covers: behavior/limits/circuit-breaker.md#2
#[test]
fn lim_3_3_and_9_5_a_hit_in_the_cache_takes_no_turn_even_with_its_source_down() {
    let harness = Harness::versioned();
    harness.run(&query_body("")).1.unwrap();
    *harness.limits.turns.refusal.lock().unwrap() = Some(LimitRejection::SourceCircuitOpen {
        retry_after_seconds: 4,
    });
    let (_, outcome) = harness.run(&query_body(""));
    assert!(receipt(&outcome.unwrap()).is_some());
    assert_eq!(harness.limits.turns.asked.lock().unwrap().len(), 1);
}

// Covers: behavior/limits/lanes-and-fairness.md#1
#[test]
fn lim_3_1_a_request_a_limit_refused_was_neither_compiled_nor_executed() {
    let harness = Harness::versioned();
    *harness.limits.refusal.lock().unwrap() = Some(LimitRejection::Concurrency);
    assert!(harness.run(&query_body("")).1.is_err());
    assert_eq!(harness.executor.executions(), 0);
    assert_eq!(harness.compiler.seen.lock().unwrap().len(), 0);
    assert!(harness.limits.turns.asked.lock().unwrap().is_empty());
}

#[test]
fn lim_4_4a_the_time_of_a_worker_process_begins_once_for_each_execution_and_never_for_a_hit() {
    let harness = queueing();
    let begun = || harness.limits.turns.begun.load(Ordering::SeqCst);
    let stream = waiting(&harness, 0);
    assert_eq!(
        begun(),
        0,
        "the wait in the queue is not the time of a worker"
    );
    harness.limits.turns.give();
    assert_eq!(ends_with(&harness, stream), None);
    assert_eq!(begun(), 1);
    harness.run(&query_body("")).1.unwrap();
    assert_eq!((harness.executor.executions(), begun()), (1, 1));
}

#[test]
fn lim_4_4_a_user_over_the_daily_quota_is_refused_before_anything_is_compiled() {
    let harness = Harness::versioned();
    let refusal = LimitRejection::Quota {
        retry_after_seconds: 3_600,
    };
    *harness.limits.quota_refusal.lock().unwrap() = Some(refusal);
    let error = harness.run(&query_body("")).1.unwrap_err();
    assert_eq!(error.code.as_str(), "ACC_LIM_QUOTA");
    assert_eq!(error.retry_after_seconds, Some(3_600));
    assert_eq!(harness.compiler.seen.lock().unwrap().len(), 0);
    let released = harness.limits.released.load(Ordering::SeqCst);
    assert_eq!(released, 1, "its slot is free again");
}

#[test]
fn lim_5_1_and_9_2_a_refused_turn_ends_the_request_with_its_code_and_when_to_retry() {
    let refusals = [
        LimitRejection::QueueFull {
            retry_after_seconds: 7,
        },
        LimitRejection::SourceCircuitOpen {
            retry_after_seconds: 7,
        },
    ];
    for refusal in refusals {
        let harness = Harness::versioned();
        *harness.limits.turns.refusal.lock().unwrap() = Some(refusal);
        let items = harness.run(&query_body("")).1.unwrap();
        assert_eq!(error_code(&items).as_deref(), Some(refusal.code().text()));
        assert_eq!(harness.executor.executions(), 0);
        let last = stages(&harness).pop().unwrap();
        assert_eq!(last.error().unwrap().retry_after_seconds, Some(7));
        assert_eq!(harness.audit.ends_after_start(), 1);
    }
}

#[test]
fn lim_11_2_a_request_that_waits_is_queued_at_its_position_until_its_turn() {
    let harness = queueing();
    harness
        .compiler
        .versions
        .lock()
        .unwrap()
        .clone_from(&accipiter_ports::PlanVersions::Unknown);
    let first = waiting(&harness, 0);
    let second = waiting(&harness, 1);
    let queued = |position| RequestState::Queued { position };
    harness.until(|| stages(&harness).contains(&queued(2)));
    harness.limits.turns.give();
    assert_eq!(ends_with(&harness, first), None);
    harness.until(|| {
        stages(&harness)
            .iter()
            .filter(|state| **state == queued(1))
            .count()
            == 2
    });
    harness.limits.turns.give();
    assert_eq!(ends_with(&harness, second), None);
    let names: Vec<_> = stages(&harness).iter().map(RequestState::name).collect();
    assert_eq!(names.iter().filter(|name| **name == "running").count(), 4);
    assert_eq!(names.last(), Some(&"succeeded"));
}

// Covers: behavior/limits/lanes-and-fairness.md#9
#[test]
fn lim_5_2_a_wait_over_the_maximum_ends_the_request_and_leaves_the_queue() {
    let harness = queueing();
    *harness.limits.turns.longest_wait.lock().unwrap() = Some(Duration::from_millis(20));
    let stream = waiting(&harness, 0);
    let code = ends_with(&harness, stream);
    assert_eq!(code.as_deref(), Some("ACC_LIM_QUEUE_TIMEOUT"));
    assert_eq!(harness.limits.turns.waiting(), 0);
    assert_eq!(harness.executor.executions(), 0);
}

#[test]
fn lim_5_2_and_8_2_a_store_of_statuses_that_does_not_answer_holds_back_no_wait() {
    let stuck = || {
        let harness = queueing();
        harness.statuses.stuck.store(true, Ordering::SeqCst);
        harness
    };
    let position = |harness: &Harness| {
        let first = RequestState::Queued { position: 1 };
        harness.until(|| stages(harness).contains(&first));
    };

    let given = stuck();
    let stream = waiting(&given, 0);
    position(&given);
    given.limits.turns.give();
    given.until(|| given.executor.executions() == 1);
    given.statuses.stuck.store(false, Ordering::SeqCst);
    assert_eq!(ends_with(&given, stream), None);
    let names: Vec<_> = stages(&given).iter().map(RequestState::name).collect();
    assert_eq!(names, ["running", "queued", "running", "succeeded"]);

    let late = stuck();
    *late.limits.turns.longest_wait.lock().unwrap() = Some(Duration::from_millis(50));
    let stream = waiting(&late, 0);
    late.until(|| late.limits.turns.waiting() == 0);
    late.statuses.stuck.store(false, Ordering::SeqCst);
    let code = ends_with(&late, stream);
    assert_eq!(code.as_deref(), Some("ACC_LIM_QUEUE_TIMEOUT"));

    let withdrawn = stuck();
    let stream = waiting(&withdrawn, 0);
    position(&withdrawn);
    drop(stream);
    withdrawn.until(|| withdrawn.limits.turns.waiting() == 0);
    withdrawn.statuses.stuck.store(false, Ordering::SeqCst);
    withdrawn.settle();
}

#[test]
fn lim_9_1a_a_plan_without_versions_also_asks_for_its_own_source() {
    let harness = Harness::new();
    *harness.compiler.tables_read.lock().unwrap() = Some(BTreeSet::new());
    harness.run(&query_body("")).1.unwrap();
    let asked = harness.limits.turns.asked.lock().unwrap().clone();
    assert_eq!(asked, [BTreeSet::from(["warehouse".to_owned()])]);
}

#[test]
fn lim_9_2_a_circuit_breaker_that_opens_ends_a_request_that_waits() {
    let harness = queueing();
    let stream = waiting(&harness, 0);
    harness
        .limits
        .turns
        .refuse(LimitRejection::SourceCircuitOpen {
            retry_after_seconds: 10,
        });
    let code = ends_with(&harness, stream);
    assert_eq!(code.as_deref(), Some("ACC_LIM_SOURCE_CIRCUIT_OPEN"));
}

#[test]
fn lim_8_2_a_cancelled_request_leaves_the_queue() {
    for by_mark in [false, true] {
        let harness = queueing();
        let received = harness.receive();
        let body = query_support::request(&query_body(""));
        let caller = query_support::identity();
        let started = harness.path.query(&received, &caller, &body);
        let stream = harness.runtime.block_on(started).unwrap();
        harness.until(|| harness.limits.turns.waiting() == 1);
        let mut kept = Some(stream);
        if by_mark {
            let mark = (received.request_id, CancelledBy::Client);
            harness.statuses.marks.lock().unwrap().push(mark);
        } else {
            kept = None;
        }
        harness.until(|| harness.limits.turns.waiting() == 0);
        harness.settle();
        drop(kept);
        assert_eq!(harness.executor.executions(), 0);
        assert_eq!(harness.limits.released.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn lim_3_4a_a_queued_request_is_not_shared_and_at_its_turn_uses_what_another_computed() {
    let harness = queueing();
    let first = waiting(&harness, 0);
    let second = waiting(&harness, 1);
    harness.limits.turns.give();
    assert_eq!(ends_with(&harness, first), None);
    harness.limits.turns.give();
    let items = harness.runtime.block_on(query_support::drain(second));
    harness.settle();
    assert_eq!(batches(&items).len(), 2);
    assert_eq!(
        harness.executor.executions(),
        1,
        "the second found it stored"
    );
    let answers = [SourceAnswer::Answered, SourceAnswer::Untold];
    assert_eq!(told(&harness), answers, "its turn went to the next");
}

#[test]
fn lim_3_4a_a_queued_request_joins_at_its_turn_the_execution_that_began_meanwhile() {
    let harness = queueing();
    harness
        .executor
        .set(Behavior::Gated(vec![vec![1]], vec![vec![2]], None));
    let first = waiting(&harness, 0);
    let second = waiting(&harness, 1);
    harness.limits.turns.give();
    harness.until(|| harness.executor.executions() == 1);
    harness.limits.turns.give();
    harness.until(|| told(&harness) == [SourceAnswer::Untold]);
    harness.executor.open_gate();
    assert_eq!(ends_with(&harness, first), None);
    assert_eq!(ends_with(&harness, second), None);
    assert_eq!(harness.executor.executions(), 1);
}

#[test]
fn lim_3_4_a_request_joins_an_execution_in_progress_without_a_turn() {
    let harness = Harness::versioned();
    harness
        .executor
        .set(Behavior::Gated(vec![vec![1]], vec![vec![2]], None));
    let first = harness.start(&query_body(""));
    harness.until(|| harness.executor.executions() == 1);
    let second = harness.start(&query_body(""));
    harness.until(|| harness.audit.starts() == 2);
    harness.executor.open_gate();
    assert_eq!(ends_with(&harness, first), None);
    assert_eq!(ends_with(&harness, second), None);
    assert_eq!(harness.limits.turns.asked.lock().unwrap().len(), 1);
}

#[test]
fn lim_9_1a_the_turn_tells_which_source_failed_and_the_client_reads_no_name() {
    let harness = Harness::versioned();
    let failure = ExecutionFailure::SourceUnavailable {
        source: Some("gold".to_owned()),
    };
    harness.executor.set(Behavior::Fail(Vec::new(), failure));
    let items = harness.run(&query_body("")).1.unwrap();
    let code = ErrorCode::ExdSourceUnavailable.text();
    assert_eq!(error_code(&items).as_deref(), Some(code));
    let failed = stages(&harness).pop().unwrap();
    let document = serde_json::to_string(failed.error().unwrap()).unwrap();
    assert!(!document.contains("gold"), "{document}");
    let gold = SourceAnswer::Unavailable(Some("gold".to_owned()));
    assert_eq!(told(&harness), [gold]);
}
