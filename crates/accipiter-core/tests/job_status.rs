//! What the owner of a job sees and does while it lives: its status, the wait for another, the list
//! and the cancellation (JOB-2.4 to JOB-2.7).

#![cfg(test)]

mod query_support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::job::JobState;
use accipiter_core::{JobCancellation, JobSettings, ResultItem};
use accipiter_ports::{ExecutionFailure, JobPhase, JobRun, Status};
use query_support::{
    Behavior, Harness, JOBS, MemoryJobs, WITHIN, cancel, ends, idle, query_body, replica, someone,
    status, waited,
};

#[test]
fn job_2_4_a_status_has_the_fields_of_its_state() {
    let (harness, store) = idle(&JobSettings { workers: 1, ..JOBS });
    harness
        .executor
        .set(Behavior::Gated(vec![vec![1, 2]], vec![], None));
    let caller = Harness::background();
    let first = harness.create(&query_body(""));
    harness.clock.advance(Duration::from_millis(1));
    let second = harness.create(&query_body(""));
    harness.start_jobs();
    harness.until(|| {
        matches!(
            store.phase(first),
            JobPhase::Running(JobRun { rows: 2, .. })
        )
    });
    harness.clock.advance(Duration::from_millis(1_500));
    let running = status(&harness, &caller, first).unwrap();
    let progress = running.progress.unwrap();
    assert_eq!(
        (&progress["elapsed_ms"], &progress["rows"]),
        (&1_500.into(), &2.into())
    );
    assert_eq!(running.queue_position, None);
    let queued = status(&harness, &caller, second).unwrap();
    assert_eq!((queued.queue_position, queued.progress), (Some(1), None));
    harness.executor.open_gate();
    harness.until(|| store.state(first) == "succeeded");
    let ended = status(&harness, &caller, first).unwrap();
    let expires_at = ended.result_expires_at.unwrap();
    assert_eq!(expires_at.as_str(), "2027-01-15T09:00:01.501000Z");
    assert!(ended.error.is_none());
}

// Covers: behavior/jobs/background.md#7
#[test]
fn job_2_5_a_status_request_waits_for_another_state() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    harness
        .executor
        .set(Behavior::Gated(vec![vec![1]], vec![], None));
    let caller = Harness::background();
    let job_id = harness.create(&query_body(""));
    harness.until(|| store.state(job_id) == "running");
    let executor = Arc::clone(&harness.executor);
    harness.runtime.spawn(async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        executor.open_gate();
    });
    let job = waited(&harness, &caller, job_id, Some(Duration::from_secs(20)));
    assert_eq!(job.unwrap().state, JobState::Succeeded);
    assert_eq!(harness.limits.released.load(Ordering::SeqCst), 1);
}

#[test]
fn job_2_5_the_wait_ends_with_its_time() {
    let (harness, store) = idle(&JobSettings {
        status_wait_max: Duration::from_secs(5),
        ..JOBS
    });
    let job_id = harness.create(&query_body(""));
    let clock = Arc::clone(&harness.clock);
    harness.runtime.spawn(async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        clock.advance(Duration::from_secs(5));
    });
    let wait = Some(Duration::from_secs(600));
    let job = waited(&harness, &Harness::background(), job_id, wait).unwrap();
    assert_eq!(job.state, JobState::Queued);
    assert_eq!(store.state(job_id), "queued");
}

#[test]
fn job_2_6_the_list_has_the_jobs_of_the_user_the_newest_first() {
    let (harness, _) = idle(&JOBS);
    let first = harness.create(&query_body(""));
    harness.create_as(&someone("bob"), &query_body(""));
    harness.clock.advance(Duration::from_secs(1));
    let second = harness.create(&query_body(""));
    let (received, caller) = (harness.receive(), Harness::background());
    let listed = harness.path.list_jobs(&received, &caller);
    let listed = harness.runtime.block_on(listed).unwrap();
    let listed: Vec<_> = listed.iter().map(|job| job.job_id.as_str()).collect();
    assert_eq!(listed, [second.to_string(), first.to_string()]);
}

#[test]
fn job_2_6_a_failed_job_is_listed_while_a_result_would_be() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    let failure = ExecutionFailure::Accipiter(ErrorCode::ExdSourceUnavailable);
    harness.executor.set(Behavior::Fail(vec![], failure));
    let job_id = harness.create(&query_body(""));
    harness.until(|| store.state(job_id) == "failed");
    status(&harness, &Harness::background(), job_id).unwrap();
    harness.clock.advance(WITHIN);
    harness.until(|| !store.jobs.lock().unwrap().contains_key(&job_id));
    let read = status(&harness, &Harness::background(), job_id);
    assert_eq!(read.unwrap_err(), "ACC_JOB_NOT_FOUND");
}

#[test]
fn job_2_7_cancelling_a_queued_job_ends_it_with_only_its_end_record() {
    let (harness, store) = idle(&JOBS);
    let job_id = harness.create(&query_body(""));
    let JobCancellation::Requested(job) = cancel(&harness, job_id) else {
        panic!("it had ended");
    };
    assert_eq!(job.state, JobState::Cancelled);
    assert_eq!(store.state(job_id), "cancelled");
    assert!(matches!(
        ends(&harness, job_id).as_slice(),
        [Status::Cancelled { .. }]
    ));
    assert_eq!(harness.audit.starts(), 0);
    let again = cancel(&harness, job_id);
    assert!(matches!(again, JobCancellation::AlreadyEnded(_)));
}

#[test]
fn job_2_7_a_replica_cancels_the_job_that_another_runs() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    harness.executor.set(Behavior::UntilCancelled);
    let job_id = harness.create(&query_body(""));
    harness.until(|| harness.executor.executions() == 1);
    assert!(matches!(
        cancel(&harness, job_id),
        JobCancellation::Requested(_)
    ));
    harness.until(|| store.phase(job_id).is_final());
    assert_eq!(store.state(job_id), "cancelled");
    assert_eq!(store.parts.lock().unwrap().len(), 0);
    assert!(matches!(
        ends(&harness, job_id).as_slice(),
        [Status::Cancelled { .. }]
    ));
}

#[test]
fn job_2_7_cancelling_an_ended_job_leaves_its_result() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    let job_id = harness.create(&query_body(""));
    harness.until(|| store.state(job_id) == "succeeded");
    let JobCancellation::AlreadyEnded(job) = cancel(&harness, job_id) else {
        panic!("it had not ended");
    };
    assert_eq!(job.state, JobState::Succeeded);
    let collected = harness.collect_as(&Harness::background(), job_id).unwrap();
    assert!(matches!(collected.last(), Some(ResultItem::Receipt(_))));
}
