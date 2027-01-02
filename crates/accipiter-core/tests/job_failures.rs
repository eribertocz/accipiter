//! What fails around a job: the store that holds it, its question, its receipt, its data and the
//! replica that ran it (JOB-1.4, JOB-2.3, JOB-3).

#![cfg(test)]

mod query_support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_core::{Collecting, JobSettings, ResultItem};
use accipiter_ports::{
    CancelledBy, CompileFailure, JobPhase, JobPlace, JobRun, LimitRejection, ManifestId, Status,
};
use query_support::{
    Behavior, Harness, JOBS, MANIFEST, MemoryJobs, cancel, ends, idle, query_body, replica,
    request, status, waited,
};

const UNAVAILABLE: &str = "ACC_OPS_STORAGE_UNAVAILABLE";

/// The code with which the job that `harness` creates fails.
fn failed(harness: &Harness, store: &MemoryJobs) -> String {
    let job_id = harness.create(&query_body(""));
    harness.until(|| store.phase(job_id).is_final());
    let JobPhase::Stopped { error, .. } = store.phase(job_id) else {
        panic!("it did not fail");
    };
    assert_eq!(store.parts.lock().unwrap().len(), 0, "nothing stays");
    assert_eq!(ends(harness, job_id).len(), 1);
    error.code.as_str().to_owned()
}

/// A replica whose first job waits at the gate while it runs, with one batch read.
fn running(store: &Arc<MemoryJobs>, settings: &JobSettings) -> (Harness, RequestId) {
    let harness = replica(store, settings);
    harness
        .executor
        .set(Behavior::Gated(vec![vec![1]], vec![vec![2]], None));
    let job_id = harness.create(&query_body(""));
    harness.until(|| harness.executor.executions() == 1);
    (harness, job_id)
}

/// The run of a job that no replica renews.
fn left() -> JobRun {
    JobRun {
        place: JobPlace::Background,
        started_at: query_support::received_at(),
        renewals: 0,
        rows: 0,
        stored_bytes: 0,
    }
}

#[test]
fn job_1_2a_without_its_store_no_job_is_created_read_nor_cancelled() {
    let (harness, store) = idle(&JOBS);
    let job_id = harness.create(&query_body(""));
    store.unavailable.store(true, Ordering::SeqCst);
    let caller = Harness::background();
    let refused = harness.try_create(&caller, &query_body(""));
    assert_eq!(refused.unwrap_err(), UNAVAILABLE);
    assert_eq!(status(&harness, &caller, job_id).unwrap_err(), UNAVAILABLE);
    assert_eq!(
        harness.collect_as(&caller, job_id).unwrap_err(),
        UNAVAILABLE
    );
    let (received, requested) = (harness.receive(), job_id.to_string());
    let listed = harness.path.list_jobs(&received, &caller);
    let listed = harness.runtime.block_on(listed).unwrap_err();
    assert_eq!(listed.code.as_str(), UNAVAILABLE);
    let cancelled = harness.path.cancel_job(&received, &caller, &requested);
    let cancelled = harness.runtime.block_on(cancelled).unwrap_err();
    assert_eq!(cancelled.code.as_str(), UNAVAILABLE);
}

#[test]
fn job_1_4_a_full_quota_says_when_the_first_result_expires() {
    let store = Arc::new(MemoryJobs::default());
    let (harness, job_id) = running(&store, &JOBS);
    harness.executor.open_gate();
    harness.until(|| store.state(job_id) == "succeeded");
    let JobPhase::Succeeded { result, .. } = store.phase(job_id) else {
        panic!("it has no result");
    };
    let harness = Harness::new().with_jobs(
        &store,
        &JobSettings {
            max_stored_bytes_per_user: result.stored_bytes,
            ..JOBS
        },
    );
    harness.clock.advance(Duration::from_secs(600));
    let (received, body) = (harness.receive(), request(&query_body("")));
    let caller = Harness::background();
    let refused = harness.path.create_job(&received, &caller, &body);
    let refused = harness.runtime.block_on(refused).unwrap_err();
    assert_eq!(refused.code.as_str(), "ACC_JOB_USER_QUOTA");
    assert_eq!(refused.retry_after_seconds, Some(3_000));
}

#[test]
fn job_1_4_a_result_over_the_total_is_not_stored() {
    let store = Arc::new(MemoryJobs::default());
    let settings = JobSettings {
        max_stored_bytes_total: 1,
        ..JOBS
    };
    assert_eq!(
        failed(&replica(&store, &settings), &store),
        "ACC_JOB_STORAGE_FULL"
    );
}

#[test]
fn job_1_4a_a_job_that_another_key_sealed_is_absent() {
    let (harness, store) = idle(&JOBS);
    let job_id = harness.create(&query_body(""));
    store.unreadable.lock().unwrap().insert(job_id);
    let other = Harness::new().with_jobs(&store, &JOBS);
    other.start_jobs();
    let read = status(&other, &Harness::background(), job_id);
    assert_eq!(read.unwrap_err(), "ACC_JOB_NOT_FOUND");
    let second = other.create(&query_body(""));
    other.until(|| store.state(second) == "succeeded");
    assert_eq!(store.state(job_id), "queued");
}

#[test]
fn job_2_3_a_job_cancelled_on_a_replica_that_went_down_ends_cancelled() {
    let (harness, store) = idle(&JOBS);
    let job_id = harness.create(&query_body(""));
    store.set(job_id, JobPhase::Running(left()));
    cancel(&harness, job_id);
    assert_eq!(store.state(job_id), "running");
    harness.start_jobs();
    harness.pause(Duration::from_millis(50));
    harness.clock.advance(Duration::from_secs(60));
    harness.until(|| store.state(job_id) == "cancelled");
    harness.until(|| !ends(&harness, job_id).is_empty());
    let ended = ends(&harness, job_id);
    let by = CancelledBy::Client;
    assert!(matches!(ended.as_slice(), [Status::Cancelled { by: it, .. }] if *it == by));
    assert_eq!(harness.executor.executions(), 0);
}

#[test]
fn job_2_3a_a_state_whose_answer_was_lost_is_still_of_its_replica() {
    let store = Arc::new(MemoryJobs::default());
    let (harness, job_id) = running(&store, &JOBS);
    store.answer_lost.store(true, Ordering::SeqCst);
    harness.until(|| !store.answer_lost.load(Ordering::SeqCst));
    harness.executor.open_gate();
    harness.until(|| store.state(job_id) == "succeeded");
    assert_eq!(store.jobs.lock().unwrap()[&job_id].0.runs, 1);
}

#[test]
fn job_2_3a_a_store_that_answers_again_in_time_keeps_the_run() {
    let store = Arc::new(MemoryJobs::default());
    let (harness, job_id) = running(&store, &JOBS);
    store.unavailable.store(true, Ordering::SeqCst);
    harness.pause(Duration::from_millis(50));
    harness.executor.open_gate();
    harness.pause(Duration::from_millis(100));
    store.unavailable.store(false, Ordering::SeqCst);
    harness.until(|| store.phase(job_id).is_final());
    assert_eq!(store.state(job_id), "succeeded");
    assert_eq!(harness.executor.executions(), 1);
}

#[test]
fn job_2_5_who_waits_counts_in_the_simultaneous_requests() {
    let (harness, _) = idle(&JOBS);
    let job_id = harness.create(&query_body(""));
    *harness.limits.concurrency_refusal.lock().unwrap() = Some(LimitRejection::Concurrency);
    let caller = Harness::background();
    status(&harness, &caller, job_id).unwrap();
    let wait = Some(Duration::from_secs(1));
    let refused = waited(&harness, &caller, job_id, wait).unwrap_err();
    assert_eq!(refused, "ACC_LIM_CONCURRENCY");
}

#[test]
fn job_1_2_a_question_that_does_not_compile_when_it_runs_fails_its_job() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    *harness.compiler.failure.lock().unwrap() = Some(CompileFailure::Rejected {
        diagnostics: vec![accipiter_ports::CompileDiagnostic {
            code: "EQRY-07".to_owned(),
            message: "Unknown metric".to_owned(),
            location: None,
        }],
        warnings: Vec::new(),
    });
    assert_eq!(failed(&harness, &store), "EQRY-07");
    assert_eq!(harness.audit.starts(), 0);
}

#[test]
fn job_1_1_a_result_whose_receipt_cannot_be_kept_fails_its_job() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    harness.kept.unavailable.store(true, Ordering::SeqCst);
    assert_eq!(failed(&harness, &store), UNAVAILABLE);
}

#[test]
fn job_1_4a_a_result_larger_than_a_part_has_several() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    *harness.limits.max_rows.lock().unwrap() = Some(10_000_000);
    *harness.limits.max_result_bytes.lock().unwrap() = Some(1 << 30);
    let rows: Vec<i64> = (0..3_000_000).collect();
    harness.executor.set(Behavior::Rows(vec![rows]));
    let job_id = harness.create(&query_body(""));
    harness.until(|| store.phase(job_id).is_final());
    assert_eq!(store.parts.lock().unwrap().len(), 2);
    let items = harness.collect_as(&Harness::background(), job_id).unwrap();
    let rows: usize = query_support::batches(&items)
        .iter()
        .map(|batch| batch.num_rows())
        .sum();
    assert_eq!(rows, 3_000_000);
    assert!(matches!(items.last(), Some(ResultItem::Receipt(_))));
}

#[test]
fn job_3_2_a_result_stays_when_its_publication_cannot_be_read() {
    let store = Arc::new(MemoryJobs::default());
    let (harness, job_id) = running(&store, &JOBS);
    harness.executor.open_gate();
    harness.until(|| store.state(job_id) == "succeeded");
    harness.regeneration.adoptions.0.lock().unwrap().clear();
    let refused = harness.collect_as(&Harness::background(), job_id);
    assert_eq!(refused.unwrap_err(), "ACC_EXD_VERSION_EXPIRED");
    assert_eq!(store.state(job_id), "succeeded");
}

#[test]
fn job_3_5_the_pass_removes_the_result_of_a_withdrawn_publication() {
    let store = Arc::new(MemoryJobs::default());
    let (harness, job_id) = running(&store, &JOBS);
    harness.executor.open_gate();
    harness.until(|| store.state(job_id) == "succeeded");
    let manifest = ManifestId::new(MANIFEST).unwrap();
    harness.publication.withdraw(manifest);
    harness.until(|| store.state(job_id) == "expired");
    harness.until(|| store.parts.lock().unwrap().is_empty());
    let refused = harness.collect_as(&Harness::background(), job_id);
    assert_eq!(
        refused.unwrap_err(),
        ErrorCode::SesPublicationWithdrawn.text()
    );
}

#[test]
fn job_2_3_a_job_interrupted_after_its_receipt_was_kept_runs_again() {
    let store = Arc::new(MemoryJobs::default());
    let (one, job_id) = running(&store, &JOBS);
    one.executor.open_gate();
    one.until(|| store.state(job_id) == "succeeded");
    let first = one.kept.kept.lock().unwrap().clone();
    // The first replica went down with its receipt kept and its end not written.
    store.set(job_id, JobPhase::Running(left()));
    drop(one);
    let two = replica(&store, &JOBS);
    two.kept.kept.lock().unwrap().clone_from(&first);
    two.pause(Duration::from_millis(50));
    two.clock.advance(Duration::from_secs(60));
    two.until(|| store.phase(job_id).is_final());
    assert_eq!(store.state(job_id), "succeeded");
    assert_eq!(
        two.kept.kept.lock().unwrap().len(),
        1,
        "that of its last run"
    );
    assert_eq!(ends(&two, job_id), [Status::Ok]);
}

/// A replica that ran its job, which gave `rows`, and takes no other look at it.
fn ended(rows: Vec<Vec<i64>>) -> (Harness, Arc<MemoryJobs>, RequestId) {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    harness.executor.set(Behavior::Rows(rows));
    let job_id = harness.create(&query_body(""));
    harness.until(|| store.state(job_id) == "succeeded");
    harness.runtime.block_on(harness.path.stop_jobs());
    (harness, store, job_id)
}

/// The code with which the collection of `job_id`, which began, was cut.
fn cut(harness: &Harness, job_id: RequestId) -> String {
    let items = harness.collect_as(&Harness::background(), job_id).unwrap();
    assert!(query_support::receipt(&items).is_none(), "no receipt");
    query_support::error_code(&items).unwrap()
}

#[test]
fn job_3_3_a_result_stays_when_a_part_cannot_be_read() {
    let (harness, store, job_id) = ended(vec![vec![1, 2]]);
    store.parts_unavailable.store(true, Ordering::SeqCst);
    assert_eq!(cut(&harness, job_id), UNAVAILABLE);
    assert_eq!(store.state(job_id), "succeeded");
    store.parts_unavailable.store(false, Ordering::SeqCst);
    let items = harness.collect_as(&Harness::background(), job_id).unwrap();
    assert!(query_support::receipt(&items).is_some());
}

#[test]
fn job_3_6_a_result_without_a_part_or_a_row_is_corrupt() {
    for is_lost in [true, false] {
        let (harness, store, job_id) = ended(vec![vec![1, 2]]);
        if is_lost {
            store.parts.lock().unwrap().clear();
        } else {
            let mut phase = store.phase(job_id);
            if let JobPhase::Succeeded { result, .. } = &mut phase {
                result.rows += 1;
            }
            store.set(job_id, phase);
        }
        assert_eq!(cut(&harness, job_id), "ACC_JOB_RESULT_CORRUPT");
        assert_eq!(store.state(job_id), "expired");
        assert_eq!(store.parts.lock().unwrap().len(), 0);
    }
}

#[test]
fn job_3_4_a_long_collection_says_that_it_goes_on() {
    let (harness, store, job_id) = ended((0..64).map(|number| vec![number]).collect());
    let (received, caller) = (harness.receive(), Harness::background());
    let requested = job_id.to_string();
    let collected = harness
        .path
        .collect(&received, &caller, (&requested, Collecting::Job), |_| true);
    let (_, mut stream) = harness.runtime.block_on(collected).unwrap();
    let read_until = || match store.phase(job_id) {
        JobPhase::Succeeded { read_until, .. } => read_until,
        phase => panic!("{phase:?}"),
    };
    let began = read_until();
    assert!(began.is_some());
    harness.runtime.block_on(async {
        for _ in 0..8 {
            assert!(matches!(stream.next().await, Some(ResultItem::Batch(_))));
            harness.clock.advance(Duration::from_secs(60));
        }
        query_support::drain(stream).await
    });
    assert!(read_until() > began);
}

#[test]
fn job_3_5_a_collection_is_the_first_to_see_its_publication_withdrawn() {
    let (harness, store, job_id) = ended(vec![vec![1]]);
    let manifest = ManifestId::new(MANIFEST).unwrap();
    harness.publication.withdraw(manifest);
    let refused = harness.collect_as(&Harness::background(), job_id);
    assert_eq!(
        refused.unwrap_err(),
        ErrorCode::SesPublicationWithdrawn.text()
    );
    assert_eq!(store.parts.lock().unwrap().len(), 0);
}

#[test]
fn job_3_2_a_result_stays_when_the_adopted_publications_cannot_be_read() {
    let (harness, store, job_id) = ended(vec![vec![1]]);
    let unreadable = &harness.regeneration.adoptions.1;
    unreadable.store(true, Ordering::SeqCst);
    let refused = harness.collect_as(&Harness::background(), job_id);
    assert_eq!(refused.unwrap_err(), UNAVAILABLE);
    assert_eq!(store.state(job_id), "succeeded");
}

#[test]
fn job_1_4a_a_job_without_its_request_fails() {
    let store = Arc::new(MemoryJobs::default());
    store.without_requests.store(true, Ordering::SeqCst);
    let harness = replica(&store, &JOBS);
    let job_id = harness.create(&query_body(""));
    harness.until(|| store.state(job_id) == "failed");
    let job = status(&harness, &Harness::background(), job_id).unwrap();
    assert_eq!(job.error.unwrap()["code"], "ACC_INTERNAL");
    assert_eq!(harness.executor.executions(), 0);
}

#[test]
fn job_2_3_a_state_whose_answer_was_lost_counts_as_written() {
    for is_running in [false, true] {
        let (harness, store) = idle(&JOBS);
        let job_id = harness.create(&query_body(""));
        if is_running {
            store.set(job_id, JobPhase::Running(left()));
            harness.start_jobs();
            harness.pause(Duration::from_millis(50));
        }
        store.answer_lost.store(true, Ordering::SeqCst);
        harness.clock.advance(Duration::from_secs(60));
        harness.start_jobs();
        harness.until(|| store.state(job_id) == "succeeded");
        assert!(!store.answer_lost.load(Ordering::SeqCst));
        assert_eq!(harness.executor.executions(), 1);
    }
}

#[test]
fn job_2_7_a_cancellation_whose_answer_was_lost_has_its_record() {
    let (harness, store) = idle(&JOBS);
    let job_id = harness.create(&query_body(""));
    store.answer_lost.store(true, Ordering::SeqCst);
    cancel(&harness, job_id);
    assert_eq!(store.state(job_id), "cancelled");
    assert_eq!(ends(&harness, job_id).len(), 1);
}

#[test]
fn job_1_4_a_work_place_without_room_takes_no_job() {
    let (harness, store) = idle(&JOBS);
    store.full.store(true, Ordering::SeqCst);
    let refused = harness.try_create(&Harness::background(), &query_body(""));
    assert_eq!(refused.unwrap_err(), "ACC_JOB_STORAGE_FULL");
    assert_eq!(store.jobs.lock().unwrap().len(), 0);
}

#[test]
fn rec_8_5_a_result_that_is_not_of_its_plan_fails_the_job() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    harness.executor.set(Behavior::OtherType);
    assert_eq!(failed(&harness, &store), "ACC_REC_RESULT_SCHEMA_MISMATCH");
}

#[test]
fn job_2_3a_a_state_that_others_always_change_first_is_left_as_it_is() {
    let (harness, store) = idle(&JOBS);
    let job_id = harness.create(&query_body(""));
    store.contended.store(true, Ordering::SeqCst);
    let (received, requested) = (harness.receive(), job_id.to_string());
    let caller = Harness::background();
    let cancelled = harness.path.cancel_job(&received, &caller, &requested);
    let refused = harness.runtime.block_on(cancelled).unwrap_err();
    assert_eq!(refused.code.as_str(), UNAVAILABLE);
    assert_eq!(store.state(job_id), "queued");
    assert_eq!(ends(&harness, job_id), []);
    let (harness, store, job_id) = ended(vec![vec![1]]);
    store.contended.store(true, Ordering::SeqCst);
    let items = harness.collect_as(&caller, job_id).unwrap();
    assert!(query_support::receipt(&items).is_some());
    store.parts.lock().unwrap().clear();
    assert_eq!(cut(&harness, job_id), "ACC_JOB_RESULT_CORRUPT");
    assert_eq!(store.state(job_id), "succeeded");
}

#[test]
fn job_2_3a_a_state_whose_answer_came_too_late_is_still_of_its_replica() {
    let store = Arc::new(MemoryJobs::default());
    let (harness, job_id) = running(&store, &JOBS);
    store.answer_late.store(true, Ordering::SeqCst);
    harness.until(|| !store.answer_late.load(Ordering::SeqCst));
    harness.pause(Duration::from_millis(50));
    harness.executor.open_gate();
    harness.until(|| store.phase(job_id).is_final());
    assert_eq!(store.state(job_id), "succeeded");
    assert_eq!(store.jobs.lock().unwrap()[&job_id].0.runs, 1);
}

#[test]
fn job_1_4a_a_part_that_cannot_be_written_fails_the_job() {
    let store = Arc::new(MemoryJobs::default());
    store.parts_unavailable.store(true, Ordering::SeqCst);
    let harness = replica(&store, &JOBS);
    assert_eq!(failed(&harness, &store), UNAVAILABLE);
}
