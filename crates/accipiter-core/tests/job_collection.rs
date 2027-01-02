//! Collecting the result of a job: with the permissions of who collects, more than once, until it
//! expires, and never a part that is not what was stored (JOB-3).

#![cfg(test)]

mod query_support;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::{ErrorCode, ExecutionCode};
use accipiter_contracts::common::ResultFormat;
use accipiter_core::{Collected, Collecting, ResultItem};
use accipiter_ports::{
    AuditEvent, CompileDiagnostic, CompileFailure, ExecutionFailure, Identity, JobPhase,
    ManifestId, Status,
};
use query_support::{
    Behavior, Harness, JOBS, MANIFEST, MemoryJobs, WITHIN, batches, error_code, query_body,
    receipt, replica, status,
};

/// A replica with a job of `body` that ended with its result.
fn stored(body: &str) -> (Harness, Arc<MemoryJobs>, RequestId) {
    let store = Arc::new(MemoryJobs::default());
    let harness = Harness::new().with_jobs(&store, &JOBS);
    harness.start_jobs();
    let job_id = harness.create(body);
    harness.until(|| store.state(job_id) == "succeeded");
    (harness, store, job_id)
}

/// What the creator of `job_id` collects.
fn collect(harness: &Harness, job_id: RequestId) -> Result<Vec<ResultItem>, String> {
    harness.collect_as(&Harness::background(), job_id)
}

/// The rows of `items`.
fn rows(items: &[ResultItem]) -> usize {
    batches(items).iter().map(|batch| batch.num_rows()).sum()
}

/// What the compiler answers to who may not see what the question names.
fn denied() -> CompileDiagnostic {
    CompileDiagnostic {
        code: "EQRY-07".to_owned(),
        message: "Unknown metric".to_owned(),
        location: None,
    }
}

/// The code of the last end record.
fn last_end(harness: &Harness) -> Status {
    let events = harness.audit.events();
    let ends = events.iter().rev().find_map(|event| match event {
        AuditEvent::RequestEnd(end) => Some(end.status.clone()),
        _ => None,
    });
    ends.unwrap()
}

// Covers: behavior/jobs/background.md#1
#[test]
fn job_1_1_a_job_has_the_fingerprint_of_the_immediate_query() {
    let (harness, _, job_id) = stored(&query_body(""));
    let (received, immediate) = harness.run(&query_body(""));
    let immediate = receipt(&immediate.unwrap()).unwrap();
    let collected = collect(&harness, job_id).unwrap();
    let fingerprint = |receipt: &str| receipt.rsplit('.').next().unwrap().to_owned();
    let collected = receipt(&collected).unwrap();
    assert_eq!(fingerprint(&collected), fingerprint(&immediate));
    assert!(!collected.contains(&received.request_id.to_string()));
}

// Covers: behavior/jobs/background.md#10
#[test]
fn job_3_3_each_collection_has_its_record_and_its_receipt_over_the_same_result() {
    let (harness, _, job_id) = stored(&query_body(""));
    harness.clock.advance(Duration::from_secs(30));
    for _ in 0..2 {
        let items = collect(&harness, job_id).unwrap();
        assert_eq!(rows(&items), 3);
        assert!(receipt(&items).is_some());
    }
    assert_eq!(harness.executor.executions(), 1);
    let issued = harness.receipts.issued.lock().unwrap();
    let [job, first, second] = issued.as_slice() else {
        panic!("{} receipts", issued.len());
    };
    assert_ne!(first.request_id, second.request_id);
    for collection in [first, second] {
        assert_eq!(collection.computed_at, job.computed_at);
        assert_eq!(collection.fingerprint, job.fingerprint);
        assert!(!collection.cache);
        assert!(collection.delivered_at > job.delivered_at);
    }
}

#[test]
fn job_3_3_the_start_record_of_a_collection_names_its_job() {
    let (harness, _, job_id) = stored(&query_body(""));
    collect(&harness, job_id).unwrap();
    let events = harness.audit.events();
    let targets: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            AuditEvent::RequestStart(start) => Some(start.asked.as_ref()?.target.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(targets, [None, Some(job_id.to_string())]);
}

#[test]
fn job_3_3_a_collection_counts_in_the_limits_of_its_lane() {
    let (harness, _, job_id) = stored(&query_body(""));
    let released = harness.limits.released.load(Ordering::SeqCst);
    collect(&harness, job_id).unwrap();
    harness.until(|| harness.limits.released.load(Ordering::SeqCst) == released + 1);
}

// Covers: behavior/jobs/background.md#9
#[test]
fn job_3_2_who_lost_a_role_collects_nothing() {
    let (harness, store, job_id) = stored(&query_body(""));
    *harness.compiler.cache_key.lock().unwrap() = Some("c".repeat(64));
    let without_role = Identity {
        roles: BTreeSet::new(),
        ..Harness::background()
    };
    let refused = harness.collect_as(&without_role, job_id).unwrap_err();
    assert_eq!(refused, "ACC_JOB_PERMISSIONS_CHANGED");
    let seen = harness.compiler.seen.lock().unwrap().last().cloned();
    assert_eq!(seen.unwrap().roles, BTreeSet::new());
    assert_eq!(
        store.parts.lock().unwrap().len(),
        0,
        "the result is removed"
    );
    // Nor with the permissions of before.
    *harness.compiler.cache_key.lock().unwrap() = None;
    let again = collect(&harness, job_id).unwrap_err();
    assert_eq!(again, "ACC_JOB_PERMISSIONS_CHANGED");
}

#[test]
fn job_3_2_a_question_that_no_longer_compiles_collects_nothing() {
    let (harness, store, job_id) = stored(&query_body(""));
    *harness.compiler.failure.lock().unwrap() = Some(CompileFailure::Rejected {
        diagnostics: vec![denied()],
        warnings: Vec::new(),
    });
    let refused = collect(&harness, job_id).unwrap_err();
    assert_eq!(refused, "ACC_JOB_PERMISSIONS_CHANGED");
    assert_eq!(store.state(job_id), "expired");
}

#[test]
fn job_3_2_a_result_stays_when_its_documents_cannot_be_read() {
    let (harness, store, job_id) = stored(&query_body(""));
    let content = harness.regeneration.versions.0.lock().unwrap().clone();
    harness.regeneration.versions.0.lock().unwrap().clear();
    collect(&harness, job_id).unwrap_err();
    assert_eq!(store.state(job_id), "succeeded");
    *harness.regeneration.versions.0.lock().unwrap() = content;
    assert_eq!(rows(&collect(&harness, job_id).unwrap()), 3);
}

#[test]
fn job_3_2_a_result_is_collected_after_its_data_cannot_be_read() {
    let (harness, _, job_id) = {
        let store = Arc::new(MemoryJobs::default());
        let settings = accipiter_core::JobSettings {
            result_ttl: Duration::from_hours(24 * 30),
            ..JOBS
        };
        let harness = Harness::new().with_jobs(&store, &settings);
        harness.start_jobs();
        let job_id = harness.create(&query_body(""));
        harness.until(|| store.state(job_id) == "succeeded");
        (harness, store, job_id)
    };
    harness.clock.advance(Duration::from_hours(24 * 8));
    assert_eq!(rows(&collect(&harness, job_id).unwrap()), 3);
}

// Covers: behavior/jobs/background.md#20
#[test]
fn job_3_3a_a_job_that_did_not_end_is_not_ready() {
    let store = Arc::new(MemoryJobs::default());
    let harness = Harness::new().with_jobs(&store, &JOBS);
    let job_id = harness.create(&query_body(""));
    let (received, caller) = (harness.receive(), Harness::background());
    let requested = job_id.to_string();
    let collected = harness
        .path
        .collect(&received, &caller, (&requested, Collecting::Job), |_| true);
    let refused = harness.runtime.block_on(collected).unwrap_err();
    assert_eq!(refused.code.as_str(), "ACC_JOB_NOT_READY");
    assert_eq!(refused.retry_after_seconds, Some(1));
}

#[test]
fn job_3_3a_a_failed_job_answers_its_error_to_each_collection() {
    let store = Arc::new(MemoryJobs::default());
    let harness = Harness::new().with_jobs(&store, &JOBS);
    harness.start_jobs();
    let failure = ExecutionFailure::Accipiter(ErrorCode::ExdSourceUnavailable);
    harness.executor.set(Behavior::Fail(vec![], failure));
    let job_id = harness.create(&query_body(""));
    harness.until(|| store.state(job_id) == "failed");
    let (received, caller) = (harness.receive(), Harness::background());
    let requested = job_id.to_string();
    let collected = harness
        .path
        .collect(&received, &caller, (&requested, Collecting::Job), |_| true);
    let refused = harness.runtime.block_on(collected).unwrap_err();
    assert_eq!(refused.code.as_str(), "ACC_EXD_SOURCE_UNAVAILABLE");
    assert_eq!(refused.request_id, received.request_id.into());
}

#[test]
fn api_3_3_a_client_that_does_not_take_the_format_of_the_job_collects_nothing() {
    let (harness, store, job_id) = stored(&query_body(r#", "result_format": "json""#));
    let (received, caller) = (harness.receive(), Harness::background());
    let requested = job_id.to_string();
    let arrow = |format| format == Collected::Result(ResultFormat::Arrow);
    let collected = harness
        .path
        .collect(&received, &caller, (&requested, Collecting::Job), arrow);
    let refused = harness.runtime.block_on(collected).unwrap_err();
    assert_eq!(refused.code.as_str(), "ACC_API_NOT_ACCEPTABLE");
    assert_eq!(store.state(job_id), "succeeded");
    let collected = harness
        .path
        .collect(&received, &caller, (&requested, Collecting::Job), |_| true);
    let (format, _) = harness.runtime.block_on(collected).unwrap();
    assert_eq!(format, Collected::Result(ResultFormat::Json));
}

// Covers: behavior/jobs/background.md#11
#[test]
fn job_3_4_a_result_expires() {
    let (harness, store, job_id) = stored(&query_body(""));
    harness.clock.advance(WITHIN);
    assert_eq!(collect(&harness, job_id).unwrap_err(), "ACC_JOB_EXPIRED");
    harness.until(|| store.parts.lock().unwrap().is_empty());
    assert_eq!(store.state(job_id), "expired");
    harness.clock.advance(Duration::from_hours(24));
    harness.until(|| store.jobs.lock().unwrap().is_empty());
    assert_eq!(collect(&harness, job_id).unwrap_err(), "ACC_JOB_NOT_FOUND");
}

#[test]
fn job_3_4_a_collection_that_began_ends() {
    let (harness, store, job_id) = stored(&query_body(""));
    harness.clock.advance(Duration::from_mins(59));
    let (received, caller) = (harness.receive(), Harness::background());
    let requested = job_id.to_string();
    let collected = harness
        .path
        .collect(&received, &caller, (&requested, Collecting::Job), |_| true);
    let (_, stream) = harness.runtime.block_on(collected).unwrap();
    harness.clock.advance(Duration::from_mins(2));
    harness.until(|| store.state(job_id) == "expired");
    assert_eq!(store.parts.lock().unwrap().len(), 1, "it is being read");
    let items = harness.runtime.block_on(query_support::drain(stream));
    assert!(receipt(&items).is_some());
    harness.clock.advance(Duration::from_mins(5));
    harness.until(|| store.parts.lock().unwrap().is_empty());
}

// Covers: behavior/jobs/background.md#12
#[test]
fn job_3_5_the_result_of_a_withdrawn_publication_is_removed() {
    let (harness, store, job_id) = stored(&query_body(""));
    harness
        .publication
        .withdraw(ManifestId::new(MANIFEST).unwrap());
    let refused = collect(&harness, job_id).unwrap_err();
    assert_eq!(refused, "ACC_SES_PUBLICATION_WITHDRAWN");
    harness.until(|| store.parts.lock().unwrap().is_empty());
    assert_eq!(collect(&harness, job_id).unwrap_err(), refused);
}

// Covers: behavior/jobs/background.md#13
#[test]
fn job_3_6_a_part_that_does_not_verify_is_not_delivered() {
    let (harness, store, job_id) = stored(&query_body(""));
    // The store gives no part that is not what was written (JOB-1.4a).
    store.parts.lock().unwrap().clear();
    let items = collect(&harness, job_id).unwrap();
    assert_eq!(batches(&items).len(), 0);
    assert_eq!(error_code(&items).unwrap(), "ACC_JOB_RESULT_CORRUPT");
    assert_eq!(receipt(&items), None);
    let expected = Status::Error {
        code: "ACC_JOB_RESULT_CORRUPT".into(),
    };
    assert_eq!(last_end(&harness), expected);
    let again = collect(&harness, job_id).unwrap_err();
    assert_eq!(again, "ACC_JOB_RESULT_CORRUPT");
}

#[test]
fn rec_2_8_a_job_in_json_has_at_most_10000_rows() {
    let store = Arc::new(MemoryJobs::default());
    let harness = Harness::new().with_jobs(&store, &JOBS);
    harness.start_jobs();
    *harness.limits.max_rows.lock().unwrap() = Some(1_000_000);
    let many = (0..10_001).collect();
    harness.executor.set(Behavior::Rows(vec![many]));
    let job_id = harness.create(&query_body(r#", "result_format": "json""#));
    harness.until(|| store.phase(job_id).is_final());
    let JobPhase::Stopped { error, .. } = store.phase(job_id) else {
        panic!("it succeeded");
    };
    assert_eq!(error.code.as_str(), "ACC_REC_RESULT_FORMAT_TOO_LARGE");
}

#[test]
fn job_3_3_a_result_without_rows_is_collected() {
    let store = Arc::new(MemoryJobs::default());
    let harness = Harness::new().with_jobs(&store, &JOBS);
    harness.start_jobs();
    harness.executor.set(Behavior::Rows(vec![]));
    let job_id = harness.create(&query_body(""));
    harness.until(|| store.state(job_id) == "succeeded");
    let items = collect(&harness, job_id).unwrap();
    assert!(matches!(items.as_slice(), [ResultItem::Receipt(_)]));
}

#[test]
fn job_4_2_a_job_has_the_limits_of_its_lane_and_their_errors() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    *harness.limits.max_rows.lock().unwrap() = Some(40);
    let failure = ExecutionFailure::Execution(ExecutionCode::ResultRowsExceeded);
    harness.executor.set(Behavior::Fail(vec![], failure));
    let job_id = harness.create(&query_body(""));
    harness.until(|| store.state(job_id) == "failed");
    assert_eq!(harness.executor.limits.lock().unwrap()[0].max_rows(), 40);
    let job = status(&harness, &Harness::background(), job_id).unwrap();
    assert_eq!(job.error.unwrap()["code"], "REXE-01");
}

#[test]
fn job_4_4_the_result_of_a_job_is_in_the_cache_too() {
    let store = Arc::new(MemoryJobs::default());
    let harness = Harness::versioned().with_jobs(&store, &JOBS);
    harness.start_jobs();
    let job_id = harness.create(&query_body(""));
    harness.until(|| store.state(job_id) == "succeeded");
    assert_eq!(harness.cache.stored().len(), 1);
    let (_, outcome) = harness.run(&query_body(""));
    assert!(matches!(
        outcome.unwrap().last(),
        Some(ResultItem::Receipt(_))
    ));
    assert_eq!(harness.executor.executions(), 1);
}
