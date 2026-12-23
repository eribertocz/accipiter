//! Stage 6 of the data request path: what is looked up, what is stored and how a hit is answered
//! (REC-7, CCH-1, CCH-2), with a cache in memory.

#![cfg(test)]

mod query_support;

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_contracts::codes::ExecutionCode;
use accipiter_core::ResultItem;
use accipiter_ports::{
    AuditEvent, Clock as _, CompileFailure, ExecutionFailure, LimitRejection, PlanVersions,
    RequestEnd, ResultSummary, Status, UtcTimestamp,
};
use query_support::{
    Behavior, Harness, NEWER_MANIFEST, RECEIVED_AT, batches, error_code, publication_of,
    query_body, receipt, table,
};

/// Runs the default question and gives its items.
fn ask(harness: &Harness) -> Vec<ResultItem> {
    harness.run(&query_body("")).1.unwrap()
}

/// The end records, in order.
fn ends(harness: &Harness) -> Vec<RequestEnd> {
    let events = harness.audit.events();
    let ends = events.into_iter().filter_map(|event| match event {
        AuditEvent::RequestEnd(end) => Some(*Box::new(end)),
        _ => None,
    });
    ends.collect()
}

/// The result of the last end record.
fn last_result(harness: &Harness) -> ResultSummary {
    ends(harness).pop().unwrap().result.unwrap()
}

#[test]
fn rec_7_1_the_key_is_the_one_of_the_plan_in_the_partition_of_its_engine() {
    let harness = Harness::versioned();
    *harness.compiler.cache_key.lock().unwrap() = Some("Key-As-Given".to_owned());
    ask(&harness);
    let stored = harness.cache.stored();
    let [(key, versions)] = stored.as_slice() else {
        panic!("one entry: {stored:?}");
    };
    assert_eq!(key.key, "Key-As-Given");
    assert_eq!(key.partition.dialect, "test");
    assert_eq!(key.partition.engine_version, "1.0.0");
    assert_eq!(versions, &["orders=t-1"]);
}

#[test]
fn rec_7_3_a_hit_has_its_own_receipt_and_audit_record_and_executes_nothing() {
    let harness = Harness::versioned();
    let first = ask(&harness);
    let second = ask(&harness);
    assert_eq!(harness.executor.executions(), 1);
    assert_eq!(batches(&second), batches(&first));
    assert_ne!(receipt(&second).unwrap(), receipt(&first).unwrap());
    let issued = harness.receipts.issued.lock().unwrap().clone();
    assert_eq!([issued[0].cache, issued[1].cache], [false, true]);
    assert_ne!(issued[0].request_id, issued[1].request_id);
    assert_eq!((harness.audit.starts(), ends(&harness).len()), (2, 2));
    let summary = last_result(&harness);
    assert!(summary.cache && !summary.shared_execution);
    assert_eq!((summary.rows, summary.bytes), (3, 24));
    assert_eq!(summary.receipt_id, issued[1].request_id.to_string());
}

// Covers: behavior/cache.md#6, behavior/cache.md#27
#[test]
fn cch_2_4b_the_receipt_of_a_hit_takes_its_instant_from_the_entry_and_the_rest_from_the_request() {
    let harness = Harness::versioned();
    ask(&harness);
    harness.clock.advance(Duration::from_secs(60));
    let orders = || table("orders", "sales.orders", Some("t-1"));
    let newer = publication_of(NEWER_MANIFEST, vec![orders()]);
    harness.publication.adopt(newer);
    ask(&harness);
    assert_eq!(harness.executor.executions(), 1);
    let issued = harness.receipts.issued.lock().unwrap().clone();
    let received = UtcTimestamp::from_unix_nanoseconds(RECEIVED_AT);
    assert_eq!(issued[1].computed_at, received);
    assert_ne!(issued[1].delivered_at, received);
    assert_eq!(issued[1].manifest_id.as_str(), NEWER_MANIFEST);
    assert_eq!(issued[1].fingerprint, issued[0].fingerprint);
    assert_eq!(issued[1].engine_version, "1.0.0");
}

#[test]
fn aud_3_5_a_lookup_is_a_stage_of_its_own_and_a_hit_has_no_execution() {
    let harness = Harness::versioned();
    harness.cache.pace.set(Duration::from_millis(4));
    harness.executor.pace.set(Duration::from_millis(11));
    ask(&harness);
    ask(&harness);
    let timings: Vec<_> = ends(&harness)
        .into_iter()
        .map(|end| end.timings_ms)
        .collect();
    assert_eq!((timings[0]["cache"], timings[0]["execute"]), (4, 11));
    assert_eq!(timings[1]["cache"], 4);
    assert!(!timings[1].contains_key("execute"));
}

#[test]
fn rec_7_2_without_data_versions_nothing_is_looked_up_nor_stored() {
    let harness = Harness::new();
    ask(&harness);
    ask(&harness);
    assert_eq!(harness.executor.executions(), 2);
    assert_eq!(harness.cache.lookups.load(Ordering::SeqCst), 0);
    assert_eq!(harness.cache.gathered(), 0);
    assert!(!ends(&harness)[0].timings_ms.contains_key("cache"));
}

#[test]
fn rec_2_8_a_json_result_of_many_batches_that_is_not_gathered_arrives_whole() {
    let harness = Harness::new();
    let many = (0..20).map(|value| vec![value]).collect();
    harness.executor.set(Behavior::Rows(many));
    let body = query_body(r#", "result_format": "json""#);
    let stream = harness.start(&body);
    let whole = harness.runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), query_support::drain(stream)).await
    });
    let items = whole.expect("the batches held for `json` do not stop the execution");
    assert_eq!(batches(&items).len(), 20);
    assert!(receipt(&items).is_some());
}

#[test]
fn cch_1_7_a_cache_that_is_off_is_not_looked_up_and_stores_nothing() {
    let harness = Harness::versioned();
    harness.cache.on.store(false, Ordering::SeqCst);
    ask(&harness);
    ask(&harness);
    assert_eq!(harness.executor.executions(), 2);
    assert_eq!(harness.cache.lookups.load(Ordering::SeqCst), 0);
    assert_eq!(harness.cache.stored(), []);
    assert!(!ends(&harness)[1].timings_ms.contains_key("cache"));
}

#[test]
fn cch_1_1_a_cache_emptied_between_two_requests_changes_no_result() {
    let harness = Harness::versioned();
    let first = ask(&harness);
    harness.cache.clear();
    let second = ask(&harness);
    assert_eq!(batches(&second), batches(&first));
    assert_eq!(harness.executor.executions(), 2);
    let issued = harness.receipts.issued.lock().unwrap().clone();
    assert_eq!(issued[0].fingerprint, issued[1].fingerprint);
}

#[test]
fn cch_2_2_an_error_or_a_cancelled_result_is_not_stored() {
    let harness = Harness::versioned();
    let failure = ExecutionFailure::Execution(ExecutionCode::TimeLimitExceeded);
    for behavior in [
        Behavior::Fail(vec![vec![1]], failure),
        Behavior::Fail(vec![vec![1]], ExecutionFailure::ResultSchemaMismatch),
        Behavior::Panic,
    ] {
        harness.executor.set(behavior);
        assert_eq!(receipt(&ask(&harness)), None);
    }
    harness.executor.set(Behavior::UntilCancelled);
    drop(harness.start(&query_body("")));
    harness.settle();
    assert_eq!(harness.cache.stored(), []);
    assert_eq!(harness.cache.held(), 0);
}

#[test]
fn cch_2_4c_the_base_table_of_a_summary_is_in_the_list_of_versions() {
    let harness = Harness::versioned();
    let tables = vec![
        table("daily", "sales.daily", Some("t-9")),
        table("orders", "sales.orders", Some("t-1")),
        table("other", "sales.other", Some("t-3")),
    ];
    harness
        .publication
        .adopt(publication_of(NEWER_MANIFEST, tables));
    let relation = |name: &str| BTreeSet::from([name.to_owned()]);
    *harness.compiler.tables_read.lock().unwrap() = Some(relation("sales.daily"));
    *harness.compiler.versions.lock().unwrap() = PlanVersions::Known {
        relations: Some(relation("sales.orders")),
    };
    ask(&harness);
    assert_eq!(harness.cache.stored()[0].1, ["daily=t-9", "orders=t-1"]);
}

// Covers: behavior/cache.md#8
#[test]
fn cch_2_4c_a_result_whose_versions_cannot_be_known_is_not_stored() {
    let relation = |name: &str| Some(BTreeSet::from([name.to_owned()]));
    let known = |relations| PlanVersions::Known { relations };
    for (read, versions) in [
        // The base of the summary is not known.
        (None, known(None)),
        // The base is no table of the publication.
        (None, known(relation("sales.absent"))),
        // Nor is what the plan reads.
        (relation("sales.absent"), known(Some(BTreeSet::new()))),
        // What the plan reads is a live table.
        (relation("web.visits"), known(Some(BTreeSet::new()))),
    ] {
        let harness = Harness::versioned();
        let tables = vec![
            table("orders", "sales.orders", Some("t-1")),
            table("visits", "web.visits", None),
        ];
        harness
            .publication
            .adopt(publication_of(NEWER_MANIFEST, tables));
        *harness.compiler.tables_read.lock().unwrap() = read;
        *harness.compiler.versions.lock().unwrap() = versions.clone();
        assert!(receipt(&ask(&harness)).is_some());
        assert_eq!(harness.cache.stored(), [], "{versions:?}");
    }
}

// Covers: behavior/cache.md#4
#[test]
fn cch_1_4_a_request_refused_before_its_plan_reaches_no_stored_result() {
    let harness = Harness::versioned();
    ask(&harness);
    let looked_up = || harness.cache.lookups.load(Ordering::SeqCst);
    assert_eq!(looked_up(), 1);
    *harness.limits.refusal.lock().unwrap() = Some(LimitRejection::Concurrency);
    assert!(harness.run(&query_body("")).1.is_err());
    *harness.limits.refusal.lock().unwrap() = None;
    *harness.compiler.failure.lock().unwrap() = Some(CompileFailure::Internal);
    assert!(harness.run(&query_body("")).1.is_err());
    assert_eq!(looked_up(), 1);
}

#[test]
fn cch_2_6_a_hit_is_compiled_with_the_permissions_of_its_own_request() {
    let harness = Harness::versioned();
    ask(&harness);
    ask(&harness);
    assert_eq!(harness.executor.executions(), 1);
    let seen = harness.compiler.seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    let subjects: Vec<_> = seen.iter().map(|seen| seen.subject.as_str()).collect();
    assert_eq!(subjects, ["company:alice"; 2]);
}

#[test]
fn rec_7_4_a_result_the_cache_no_longer_gives_is_executed_again() {
    let harness = Harness::versioned();
    let first = ask(&harness);
    harness.cache.failing.store(true, Ordering::SeqCst);
    let second = ask(&harness);
    assert_eq!(batches(&second), batches(&first));
    assert!(receipt(&second).is_some());
    assert_eq!(harness.executor.executions(), 2);
    assert!(!last_result(&harness).cache);
}

// Covers: behavior/cache.md#26
#[test]
fn cch_2_4a_a_hit_over_the_limits_of_who_asks_ends_as_its_execution_would() {
    let harness = Harness::versioned();
    let rows = |count: i64| (0..count).collect::<Vec<_>>();
    harness
        .executor
        .set(Behavior::Rows(vec![rows(40), rows(40)]));
    ask(&harness);
    harness.compiler.plan_limits.lock().unwrap().max_rows = Some(79);
    let items = ask(&harness);
    assert_eq!(error_code(&items).as_deref(), Some("REXE-01"));
    assert_eq!(batches(&items).len(), 0);
    harness.compiler.plan_limits.lock().unwrap().max_rows = Some(80);
    *harness.limits.max_result_bytes.lock().unwrap() = Some(639);
    let items = ask(&harness);
    assert_eq!(error_code(&items).as_deref(), Some("ACC_LIM_RESULT_BYTES"));
    assert_eq!(batches(&items).len(), 0);
    *harness.limits.max_result_bytes.lock().unwrap() = Some(640);
    assert!(receipt(&ask(&harness)).is_some());
    assert_eq!(harness.executor.executions(), 1);
}

// Covers: behavior/cache.md#26
#[test]
fn cch_2_4a_a_hit_asked_in_json_keeps_the_rows_of_its_format() {
    let harness = Harness::versioned();
    let json = query_body(r#", "result_format": "json""#);
    harness
        .executor
        .set(Behavior::Rows(vec![(0..10_001).collect()]));
    ask(&harness);
    let items = harness.run(&json).1.unwrap();
    // The rows of the lane come first: the double does not apply them to an execution.
    assert_eq!(error_code(&items).as_deref(), Some("REXE-01"));
    *harness.limits.max_rows.lock().unwrap() = Some(1 << 20);
    let items = harness.run(&json).1.unwrap();
    assert_eq!(
        error_code(&items).as_deref(),
        Some("ACC_REC_RESULT_FORMAT_TOO_LARGE")
    );
    assert_eq!(batches(&items).len(), 0);
    assert_eq!(harness.executor.executions(), 1);
}

#[test]
fn cch_5_3_a_delivery_holds_its_entry_until_its_client_took_it() {
    let harness = Harness::versioned();
    harness
        .executor
        .set(Behavior::Rows((0..9).map(|value| vec![value]).collect()));
    ask(&harness);
    let mut stream = harness.start(&query_body(""));
    let first = harness.runtime.block_on(stream.next());
    assert!(matches!(first, Some(ResultItem::Batch(_))));
    harness.cache.clear();
    assert_eq!(harness.cache.held(), 9);
    let items = harness.runtime.block_on(query_support::drain(stream));
    assert_eq!(batches(&items).len(), 8);
    harness.until(|| harness.cache.held() == 0);
}

#[test]
fn rec_12_2_a_hit_whose_client_leaves_is_recorded_as_cancelled() {
    let harness = Harness::versioned();
    harness
        .executor
        .set(Behavior::Rows((0..9).map(|value| vec![value]).collect()));
    ask(&harness);
    drop(harness.start(&query_body("")));
    harness.settle();
    let end = ends(&harness).pop().unwrap();
    assert!(matches!(end.status, Status::Cancelled { .. }), "{end:?}");
}

#[test]
fn rec_11_2_a_hit_delivers_nothing_without_its_start_record() {
    let harness = Harness::versioned();
    ask(&harness);
    harness.audit.unavailable.store(true, Ordering::SeqCst);
    let error = harness.run(&query_body("")).1.unwrap_err();
    assert_eq!(error.code.as_str(), "ACC_AUD_UNAVAILABLE");
}

/// The time from the start of a test until after the window of its publications.
const PAST_THE_WINDOW: Duration = Duration::from_hours(8 * 24);

#[test]
fn cch_1_1_a_hit_past_the_window_of_its_publication_ends_as_its_execution_would() {
    let ticket = r#", "session": "eyJhbGciOiJFZERTQSJ9.e30.c2lnbmF0dXJl""#;
    for (extra, code) in [
        ("", "ACC_EXD_VERSION_EXPIRED"),
        (ticket, "ACC_SES_PINNED_STATE_GONE"),
    ] {
        let harness = Harness::versioned();
        let body = query_body(extra);
        assert!(receipt(&harness.run(&body).1.unwrap()).is_some());
        assert!(receipt(&harness.run(&body).1.unwrap()).is_some());
        assert!(last_result(&harness).cache, "within the window it is a hit");
        harness.clock.advance(PAST_THE_WINDOW);
        let items = harness.run(&body).1.unwrap();
        assert_eq!(error_code(&items).as_deref(), Some(code));
        assert_eq!(batches(&items).len(), 0);
        assert_eq!(harness.executor.executions(), 1);
    }
}

#[test]
fn cch_1_1_a_hit_past_the_window_is_retried_once_over_the_publication_that_replaced_it() {
    let harness = Harness::versioned();
    ask(&harness);
    harness.clock.advance(PAST_THE_WINDOW);
    let later = harness.clock.now_utc().unix_nanoseconds() + 1;
    let orders = table("orders", "sales.orders", Some("t-1"));
    let newer = query_support::readable_until(NEWER_MANIFEST, vec![orders], later);
    harness.publication.adopt_after_next_read(newer);
    let items = ask(&harness);
    assert!(receipt(&items).is_some());
    assert!(last_result(&harness).cache);
    let issued = harness.receipts.issued.lock().unwrap().clone();
    assert_eq!(issued[1].manifest_id.as_str(), NEWER_MANIFEST);
    assert_eq!(
        (harness.audit.starts(), harness.executor.executions()),
        (3, 1)
    );
}
