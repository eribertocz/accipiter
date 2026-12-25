//! One execution for identical requests (REC-9).

#![cfg(test)]

mod query_support;

use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_contracts::codes::ErrorCode;
use accipiter_core::{ResultItem, ResultStream};
use accipiter_ports::{
    AuditEvent, CancelledBy, ExecutionFailure, PlanLimits, PlanVersions, Status,
};
use query_support::{
    Behavior, Harness, MANIFEST, NEWER_MANIFEST, PINNED_MANIFEST, batches, error_code,
    publication_of, query_body, receipt, table,
};

/// An execution that delivers `[1]`, waits for the gate, then delivers `[2]`.
fn gated() -> Behavior {
    Behavior::Gated(vec![vec![1]], vec![vec![2]], None)
}

/// `count` requests of the default question, started one after another.
fn started(harness: &Harness, count: usize) -> Vec<ResultStream> {
    let streams = (0..count).map(|_| harness.start(&query_body("")));
    streams.collect()
}

/// Every item of each of `streams`, once their ends are recorded, whatever the other requests do.
fn drained(harness: &Harness, streams: Vec<ResultStream>) -> Vec<Vec<ResultItem>> {
    let requests: Vec<_> = streams.iter().map(ResultStream::request_id).collect();
    let results = harness.runtime.block_on(async {
        let mut results = Vec::new();
        for stream in streams {
            results.push(query_support::drain(stream).await);
        }
        results
    });
    for request_id in requests {
        harness.until(|| harness.audit.has_ended(request_id));
    }
    results
}

/// The rows of `items`, by batch.
fn rows(items: &[ResultItem]) -> Vec<usize> {
    let batches = batches(items);
    batches.iter().map(|batch| batch.num_rows()).collect()
}

/// How many end records state that the execution was shared.
fn shared(harness: &Harness) -> usize {
    let events = harness.audit.events();
    let shared = events.iter().filter(|event| match event {
        AuditEvent::RequestEnd(end) => {
            let result = end.result.as_ref();
            result.is_some_and(|result| result.shared_execution)
        }
        _ => false,
    });
    shared.count()
}

/// Waits until `count` executions began.
fn executing(harness: &Harness, count: usize) {
    harness.until(|| harness.executor.executions() == count);
}

// Covers: behavior/request-path.md#16
#[test]
fn rec_9_1_one_hundred_identical_requests_execute_once() {
    for on in [true, false] {
        let harness = Harness::versioned();
        harness.cache.on.store(on, Ordering::SeqCst);
        harness.executor.set(gated());
        let streams = started(&harness, 100);
        harness.executor.open_gate();
        let results = drained(&harness, streams);
        assert_eq!(harness.executor.executions(), 1, "cache on: {on}");
        let mut receipts: Vec<_> = results
            .iter()
            .map(|items| receipt(items).unwrap())
            .collect();
        receipts.sort();
        receipts.dedup();
        assert_eq!(receipts.len(), 100, "each request has its own receipt");
        assert!(results.iter().all(|items| rows(items) == [1, 1]));
        assert_eq!(harness.audit.starts(), 100);
        assert_eq!(harness.audit.ends_after_start(), 100);
        assert_eq!(shared(&harness), 99);
        assert_eq!(harness.limits.released.load(Ordering::SeqCst), 100);
    }
}

#[test]
fn rec_9_1b_the_first_receives_the_result_while_it_is_computed() {
    let harness = Harness::versioned();
    harness.executor.set(gated());
    let mut streams = started(&harness, 2);
    let mut first = streams.remove(0);
    let batch = harness.runtime.block_on(first.next());
    assert!(matches!(batch, Some(ResultItem::Batch(_))));
    let waiting = harness.runtime.block_on(async {
        tokio::time::timeout(Duration::from_millis(50), streams[0].next()).await
    });
    assert!(waiting.is_err(), "the second waits for the complete result");
    harness.executor.open_gate();
    streams.push(first);
    let results = drained(&harness, streams);
    assert_eq!([rows(&results[0]).len(), rows(&results[1]).len()], [2, 1]);
}

#[test]
fn rec_9_1b_a_first_client_that_does_not_read_does_not_hold_the_others() {
    let harness = Harness::versioned();
    let many: Vec<Vec<i64>> = (0..50).map(|value| vec![value]).collect();
    harness
        .executor
        .set(Behavior::Gated(Vec::new(), many, None));
    let mut streams = started(&harness, 2);
    let first = streams.remove(0);
    harness.executor.open_gate();
    let second = harness
        .runtime
        .block_on(query_support::drain(streams.remove(0)));
    assert_eq!(rows(&second).len(), 50);
    let results = drained(&harness, vec![first]);
    assert_eq!(rows(&results[0]).len(), 50);
    assert!(receipt(&results[0]).is_some());
}

// Covers: behavior/request-path.md#17
#[test]
fn rec_9_3_a_cancelled_request_withdraws_alone_whichever_it_is() {
    for leaving in [0, 1] {
        let harness = Harness::versioned();
        harness.executor.set(gated());
        let mut streams = started(&harness, 2);
        executing(&harness, 1);
        drop(streams.remove(leaving));
        harness.until(|| harness.audit.ends_after_start() == 1);
        assert!(!harness.executor.cancelled.load(Ordering::SeqCst));
        harness.executor.open_gate();
        let results = drained(&harness, streams);
        assert_eq!(rows(&results[0]), [1, 1], "the one that leaves: {leaving}");
        assert!(receipt(&results[0]).is_some());
        assert_eq!(harness.executor.executions(), 1);
        assert_eq!(harness.cache.stored().len(), 1, "CCH-2.1b");
    }
}

#[test]
fn cch_2_1b_a_result_whose_first_client_left_is_stored_for_the_others() {
    let harness = Harness::versioned();
    harness.executor.set(gated());
    let mut streams = started(&harness, 2);
    executing(&harness, 1);
    drop(streams.remove(0));
    harness.until(|| harness.audit.ends_after_start() == 1);
    harness.executor.open_gate();
    drained(&harness, streams);
    let later = harness.run(&query_body("")).1.unwrap();
    assert_eq!(rows(&later), [1, 1]);
    assert_eq!(harness.executor.executions(), 1);
}

#[test]
fn rec_9_3_the_execution_is_cancelled_when_no_request_is_left() {
    let harness = Harness::versioned();
    harness.executor.set(Behavior::UntilCancelled);
    let streams = started(&harness, 3);
    executing(&harness, 1);
    drop(streams);
    harness.settle();
    assert!(harness.executor.cancelled.load(Ordering::SeqCst));
    assert_eq!(harness.executor.executions(), 1);
    assert_eq!(harness.audit.ends_after_start(), 3);
    assert_eq!(harness.cache.stored(), []);
    // Who asks after that gets an execution of its own.
    harness.executor.set(Behavior::Rows(vec![vec![4]]));
    assert!(receipt(&harness.run(&query_body("")).1.unwrap()).is_some());
}

#[test]
fn rec_9_3_a_request_that_waits_sees_its_cancellation_mark() {
    let harness = Harness::versioned();
    harness.executor.set(gated());
    let mut streams = started(&harness, 2);
    let second = streams.remove(1);
    let marked = (second.request_id(), CancelledBy::Operator);
    harness.statuses.marks.lock().unwrap().push(marked);
    let items = harness.runtime.block_on(query_support::drain(second));
    assert_eq!(error_code(&items).as_deref(), Some("ACC_REC_CANCELLED"));
    harness.executor.open_gate();
    assert!(receipt(&drained(&harness, streams)[0]).is_some());
    let events = harness.audit.events();
    assert!(events.iter().any(|event| matches!(
        event,
        AuditEvent::RequestEnd(end)
            if matches!(end.status, Status::Cancelled { by: CancelledBy::Operator, .. })
    )));
}

#[test]
fn rec_9_4_a_failure_reaches_every_request_with_its_own_identifier() {
    let harness = Harness::versioned();
    let failure = ExecutionFailure::Accipiter(ErrorCode::ExdSourceUnavailable);
    harness
        .executor
        .set(Behavior::Gated(vec![vec![1]], Vec::new(), Some(failure)));
    let streams = started(&harness, 3);
    let ids: Vec<String> = streams
        .iter()
        .map(|stream| stream.request_id().to_string())
        .collect();
    harness.executor.open_gate();
    for (items, id) in drained(&harness, streams).iter().zip(ids) {
        let Some(ResultItem::Error(error)) = items.last() else {
            panic!("an error ends the result");
        };
        assert_eq!(error.code.as_str(), "ACC_EXD_SOURCE_UNAVAILABLE");
        assert_eq!(error.request_id.as_str(), id);
    }
    assert_eq!(harness.executor.executions(), 1);
}

#[test]
fn rec_9_4_an_unexpected_failure_reaches_every_request_and_the_next_one_executes() {
    let harness = Harness::versioned();
    harness.executor.set(Behavior::Panic);
    let streams = started(&harness, 3);
    for items in drained(&harness, streams) {
        assert_eq!(error_code(&items).as_deref(), Some("ACC_INTERNAL"));
    }
    harness.executor.set(Behavior::Rows(vec![vec![1]]));
    assert!(receipt(&harness.run(&query_body("")).1.unwrap()).is_some());
}

// Covers: behavior/request-path.md#18
#[test]
fn rec_9_5_without_data_versions_no_execution_is_shared() {
    let harness = Harness::new();
    harness.executor.set(gated());
    let streams = started(&harness, 2);
    executing(&harness, 2);
    harness.executor.open_gate();
    let results = drained(&harness, streams);
    assert!(results.iter().all(|items| receipt(items).is_some()));
    assert_eq!(shared(&harness), 0);
}

// Covers: behavior/request-path.md#18a
#[test]
fn rec_9_1a_only_executions_of_the_same_limits_are_shared() {
    let timeout = |seconds| PlanLimits {
        timeout: Some(Duration::from_secs(seconds)),
        max_rows: None,
    };
    let rows = |rows| PlanLimits {
        timeout: Some(Duration::from_secs(5)),
        max_rows: Some(rows),
    };
    for (one, other) in [(timeout(5), timeout(6)), (rows(10), rows(11))] {
        let harness = Harness::versioned();
        harness.executor.set(gated());
        *harness.compiler.plan_limits.lock().unwrap() = one;
        let mut streams = started(&harness, 1);
        *harness.compiler.plan_limits.lock().unwrap() = other;
        streams.extend(started(&harness, 1));
        executing(&harness, 2);
        harness.executor.open_gate();
        assert_eq!(shared_receipts(&harness, streams), (0, 2));
    }
    let harness = Harness::versioned();
    harness.executor.set(gated());
    let mut streams = started(&harness, 1);
    *harness.limits.max_result_bytes.lock().unwrap() = Some(1 << 20);
    streams.extend(started(&harness, 1));
    executing(&harness, 2);
    harness.executor.open_gate();
    assert_eq!(shared_receipts(&harness, streams), (0, 2));
}

/// The requests of `streams` that shared an execution, and those that got a receipt.
fn shared_receipts(harness: &Harness, streams: Vec<ResultStream>) -> (usize, usize) {
    let results = drained(harness, streams);
    let receipts = results.iter().filter(|items| receipt(items).is_some());
    (shared(harness), receipts.count())
}

#[test]
fn rec_9_1a_an_execution_that_began_before_a_purge_is_not_shared_after_it() {
    let harness = Harness::versioned();
    harness.executor.set(gated());
    let mut streams = started(&harness, 1);
    executing(&harness, 1);
    harness.cache.mark.store(1, Ordering::SeqCst);
    harness.cache.least_mark.store(1, Ordering::SeqCst);
    streams.extend(started(&harness, 2));
    executing(&harness, 2);
    harness.executor.open_gate();
    // The second and the third share the second execution.
    assert_eq!(shared_receipts(&harness, streams), (1, 3));
    assert_eq!(harness.executor.executions(), 2);
}

#[test]
fn rec_9_1a_the_timeout_of_a_request_runs_while_it_waits() {
    let harness = Harness::versioned();
    harness.executor.set(gated());
    harness.compiler.plan_limits.lock().unwrap().timeout = Some(Duration::from_millis(80));
    let mut streams = started(&harness, 2);
    let second = harness
        .runtime
        .block_on(query_support::drain(streams.remove(1)));
    assert_eq!(error_code(&second).as_deref(), Some("REXE-02"));
    harness.executor.open_gate();
    assert!(receipt(&drained(&harness, streams)[0]).is_some());
}

// Covers: behavior/request-path.md#18b, behavior/cache.md#10
#[test]
fn rec_9_1b_a_result_that_cannot_be_gathered_is_executed_by_each() {
    let harness = Harness::versioned();
    harness.cache.gather_at_most(1);
    harness.executor.set(gated());
    let streams = started(&harness, 4);
    executing(&harness, 1);
    harness.executor.open_gate();
    let results = drained(&harness, streams);
    assert!(results.iter().all(|items| rows(items) == [1, 1]));
    assert!(results.iter().all(|items| receipt(items).is_some()));
    assert_eq!(harness.executor.executions(), 4);
    assert_eq!(shared(&harness), 0);
    harness.until(|| harness.cache.held() == 0);
}

#[test]
fn rec_9_1b_who_goes_on_alone_has_its_whole_timeout() {
    let harness = Harness::versioned();
    harness.cache.gather_at_most(1);
    harness.executor.set(gated());
    harness.compiler.plan_limits.lock().unwrap().timeout = Some(Duration::from_millis(300));
    let streams = started(&harness, 2);
    harness
        .runtime
        .block_on(async { tokio::time::sleep(Duration::from_millis(100)).await });
    harness.executor.open_gate();
    assert_eq!(shared_receipts(&harness, streams), (0, 2));
    let limits = harness.executor.limits.lock().unwrap().clone();
    assert!(
        limits
            .iter()
            .all(|limits| limits.timeout() == Duration::from_millis(300))
    );
}

#[test]
fn rec_9_2_requests_that_differ_only_in_what_they_pinned_share_and_state_their_own() {
    let harness = Harness::versioned();
    harness.executor.set(gated());
    let mut streams = started(&harness, 1);
    let orders = table("sales.orders", Some("t-1"));
    harness
        .publication
        .adopt(publication_of(NEWER_MANIFEST, vec![orders]));
    streams.extend(started(&harness, 1));
    harness.executor.open_gate();
    assert_eq!(shared_receipts(&harness, streams), (1, 2));
    let issued = harness.receipts.issued.lock().unwrap().clone();
    let mut manifests: Vec<_> = issued.iter().map(|facts| &facts.manifest_id).collect();
    manifests.dedup();
    assert_eq!(manifests.len(), 2);
    assert!(issued.iter().all(|facts| !facts.cache));
}

#[test]
fn ses_7_5_each_request_that_shared_an_expired_execution_is_retried_once() {
    let harness = Harness::versioned();
    let expired = ExecutionFailure::Accipiter(ErrorCode::ExdVersionExpired);
    let first = Behavior::Gated(Vec::new(), Vec::new(), Some(expired));
    harness.executor.sequence.lock().unwrap().push_back(first);
    let streams = started(&harness, 3);
    executing(&harness, 1);
    let orders = table("sales.orders", Some("t-2"));
    harness
        .publication
        .adopt(publication_of(NEWER_MANIFEST, vec![orders]));
    harness.executor.open_gate();
    let results = drained(&harness, streams);
    assert!(results.iter().all(|items| receipt(items).is_some()));
    assert_eq!(harness.audit.starts(), 6);
}

#[test]
fn cch_1_1_a_shared_result_past_the_window_of_who_waits_is_not_given() {
    let harness = Harness::versioned();
    harness.executor.set(gated());
    let mut streams = started(&harness, 2);
    executing(&harness, 1);
    harness.clock.advance(Duration::from_hours(8 * 24));
    harness.executor.open_gate();
    let second = drained(&harness, vec![streams.remove(1)]);
    assert_eq!(
        error_code(&second[0]).as_deref(),
        Some("ACC_EXD_VERSION_EXPIRED")
    );
    assert_eq!(batches(&second[0]).len(), 0);
}

#[test]
fn rec_9_4_the_expiry_of_one_publication_does_not_reach_who_reads_another() {
    let ticket = r#", "session": "eyJhbGciOiJFZERTQSJ9.e30.c2lnbmF0dXJl""#;
    for (extra, manifest) in [("", NEWER_MANIFEST), (ticket, PINNED_MANIFEST)] {
        let harness = Harness::versioned();
        let expired = ExecutionFailure::Accipiter(ErrorCode::ExdVersionExpired);
        let first = Behavior::Gated(Vec::new(), Vec::new(), Some(expired));
        harness.executor.sequence.lock().unwrap().push_back(first);
        let old = started(&harness, 2);
        executing(&harness, 1);
        if extra.is_empty() {
            let orders = table("sales.orders", Some("t-1"));
            harness
                .publication
                .adopt(publication_of(NEWER_MANIFEST, vec![orders]));
        }
        let body = query_body(extra);
        let other: Vec<_> = (0..3).map(|_| harness.start(&body)).collect();
        harness.executor.open_gate();
        for items in drained(&harness, other) {
            assert!(receipt(&items).is_some(), "{:?}", error_code(&items));
        }
        drained(&harness, old);
        // Only the two that read the expired publication end with its code, retried or not.
        assert_eq!(expired_ends(&harness), 2);
        let issued = harness.receipts.issued.lock().unwrap().clone();
        let read = issued
            .iter()
            .filter(|facts| facts.manifest_id.as_str() == manifest);
        assert!(read.count() >= 3);
    }
}

/// How many attempts ended with `ACC_EXD_VERSION_EXPIRED`.
fn expired_ends(harness: &Harness) -> usize {
    let events = harness.audit.events();
    let ends = events.iter().filter(|event| {
        matches!(event, AuditEvent::RequestEnd(end)
            if matches!(&end.status, Status::Error { code } if code == "ACC_EXD_VERSION_EXPIRED"))
    });
    ends.count()
}

#[test]
fn rec_9_1_the_memory_of_the_shared_result_is_given_back() {
    let harness = Harness::versioned();
    harness.cache.on.store(false, Ordering::SeqCst);
    harness.executor.set(gated());
    let streams = started(&harness, 5);
    harness.executor.open_gate();
    drained(&harness, streams);
    harness.until(|| harness.cache.held() == 0);
}

#[test]
fn rec_9_1a_the_cache_is_told_which_versions_are_known_and_whether_they_are_all() {
    let cases = [
        // The tables that the summaries are computed from are not known.
        (None, vec!["sales.orders=t-1"], false),
        (Some(vec![]), vec!["sales.orders=t-1"], true),
        // A summary whose base table is live, or is not in the publication.
        (Some(vec!["web.visits"]), vec!["sales.orders=t-1"], false),
        (Some(vec!["web.unknown"]), vec!["sales.orders=t-1"], false),
        (
            Some(vec!["base.lines"]),
            vec!["base.lines=t-3", "sales.orders=t-1"],
            true,
        ),
    ];
    for (also, known, complete) in cases {
        let tables = vec![
            table("sales.orders", Some("t-1")),
            table("web.visits", None),
            table("base.lines", Some("t-3")),
        ];
        let harness = Harness::versioned();
        harness.publication.adopt(publication_of(MANIFEST, tables));
        let relations = also.map(|also| also.into_iter().map(str::to_owned).collect());
        *harness.compiler.versions.lock().unwrap() = PlanVersions::Known { relations };
        harness.executor.set(gated());
        let streams = started(&harness, 2);
        harness.until(|| !harness.cache.shareable.lock().unwrap().is_empty());
        harness.executor.open_gate();
        drained(&harness, streams);
        let asked = harness.cache.shareable.lock().unwrap()[0].clone();
        let read = asked.known.as_slice().iter();
        let read: Vec<String> = read
            .map(|version| format!("{}={}", version.table, version.token))
            .collect();
        assert_eq!(
            (read, asked.complete),
            (known.iter().map(ToString::to_string).collect(), complete)
        );
        // Only a result whose versions are all known is stored.
        assert_eq!(harness.cache.stored().len(), usize::from(complete));
    }
}
