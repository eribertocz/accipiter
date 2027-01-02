//! The life of a job: created, queued, run by one replica, interrupted, cancelled and ended
//! (JOB-1, JOB-2).

#![cfg(test)]

mod query_support;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::job::JobState;
use accipiter_core::JobSettings;
use accipiter_ports::{
    AuditEvent, JobPhase, JobPlace, JobRun, JobStore as _, LimitRejection, ManifestId, Status,
};
use query_support::{
    Behavior, Harness, JOBS, MANIFEST, MemoryJobs, MemoryKeys, ends, idle, query_body, replica,
    request, someone, status,
};

fn error(code: ErrorCode) -> Status {
    Status::Error {
        code: code.text().into(),
    }
}

/// The lanes of the start records.
fn start_lanes(harness: &Harness) -> Vec<String> {
    let events = harness.audit.events();
    let starts = events.iter().filter_map(|event| match event {
        AuditEvent::RequestStart(start) => start.context.lane,
        _ => None,
    });
    starts
        .map(|lane| {
            serde_json::to_value(lane)
                .unwrap()
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

#[test]
fn job_1_1_a_job_runs_in_the_lane_background_with_its_records_and_its_receipt() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    let job_id = harness.create(&query_body(""));
    harness.until(|| store.state(job_id) == "succeeded");
    assert_eq!(start_lanes(&harness), ["background"]);
    assert_eq!(ends(&harness, job_id), [Status::Ok]);
    let kept = harness.kept.kept.lock().unwrap();
    let receipts: Vec<_> = kept.iter().map(|(request_id, _, _)| *request_id).collect();
    assert_eq!(receipts, [job_id]);
}

#[test]
fn job_1_2_a_job_keeps_what_it_pinned_and_who_created_it() {
    let (harness, store) = idle(&JOBS);
    let job_id = harness.create(&query_body(""));
    *harness.models.0.lock().unwrap() =
        accipiter_ports::ActiveModelState::Active(query_support::model('c'));
    harness.start_jobs();
    harness.until(|| store.state(job_id) == "succeeded");
    let seen = harness.compiler.seen.lock().unwrap().clone();
    assert_eq!(
        seen.len(),
        1,
        "it compiles when it runs, not when it is created"
    );
    assert_eq!(seen[0].model, "a".repeat(64));
    assert_eq!(seen[0].manifest, MANIFEST);
    assert_eq!(seen[0].reference_time, "2027-01-15T08:00:00.000000Z");
    assert_eq!(seen[0].roles, BTreeSet::from(["analyst".to_owned()]));
}

#[test]
fn job_1_2a_creating_reading_and_listing_record_nothing() {
    let (harness, _) = idle(&JOBS);
    let job_id = harness.create(&query_body(""));
    status(&harness, &Harness::background(), job_id).unwrap();
    assert_eq!(harness.audit.events().len(), 0);
}

#[test]
fn job_1_2a_a_refused_creation_has_its_end_record() {
    let (harness, _) = idle(&JOBS);
    *harness.limits.quota_refusal.lock().unwrap() = Some(LimitRejection::Quota {
        retry_after_seconds: 9,
    });
    let refused = harness.try_create(&Harness::background(), &query_body(""));
    assert_eq!(refused.unwrap_err(), "ACC_LIM_QUOTA");
    let events = harness.audit.events();
    let [AuditEvent::RequestEnd(end)] = events.as_slice() else {
        panic!("{events:?}");
    };
    assert_eq!(end.status, error(ErrorCode::LimQuota));
}

// Covers: behavior/jobs/background.md#4
#[test]
fn job_1_5_the_job_of_another_user_does_not_exist() {
    let (harness, _) = idle(&JOBS);
    let job_id = harness.create(&query_body(""));
    let other = someone("bob");
    assert_eq!(
        status(&harness, &other, job_id).unwrap_err(),
        "ACC_JOB_NOT_FOUND"
    );
    assert_eq!(
        harness.collect_as(&other, job_id).unwrap_err(),
        "ACC_JOB_NOT_FOUND"
    );
    let received = harness.receive();
    let requested = job_id.to_string();
    let cancelled = harness.path.cancel_job(&received, &other, &requested);
    let refused = harness.runtime.block_on(cancelled).unwrap_err();
    assert_eq!(refused.code.as_str(), "ACC_JOB_NOT_FOUND");
    let listed = harness.path.list_jobs(&received, &other);
    assert_eq!(harness.runtime.block_on(listed).unwrap(), Vec::new());
}

// Covers: behavior/jobs/background.md#16
#[test]
fn job_1_6_without_jobs_none_is_created_and_none_exists() {
    let harness = Harness::new();
    let refused = harness.try_create(&Harness::background(), &query_body(""));
    assert_eq!(refused.unwrap_err(), "ACC_JOB_NOT_ENABLED");
    let unknown = harness.receive().request_id;
    let read = status(&harness, &Harness::background(), unknown);
    assert_eq!(read.unwrap_err(), "ACC_JOB_NOT_FOUND");
}

// Covers: behavior/jobs/background.md#15
#[test]
fn job_1_4_a_user_that_stores_its_maximum_creates_no_other() {
    let store = Arc::new(MemoryJobs::default());
    let settings = JobSettings {
        max_stored_bytes_per_user: 1,
        ..JOBS
    };
    let harness = Harness::new().with_jobs(&store, &settings);
    let first = harness.create(&query_body(""));
    harness.start_jobs();
    harness.until(|| store.phase(first).is_final());
    // It passed the quota while it stored its result: nothing of it stays.
    let JobPhase::Stopped { error, .. } = store.phase(first) else {
        panic!("it did not fail");
    };
    assert_eq!(error.code.as_str(), "ACC_JOB_USER_QUOTA");
    assert_eq!(store.parts.lock().unwrap().len(), 0);
    assert_eq!(
        ends(&harness, first),
        [self::error(ErrorCode::JobUserQuota)]
    );
}

#[test]
fn job_1_4_room_is_asked_before_a_job_is_created() {
    for (settings, code) in [
        (
            JobSettings {
                max_stored_bytes_per_user: 5,
                ..JOBS
            },
            "ACC_JOB_USER_QUOTA",
        ),
        (
            JobSettings {
                max_stored_bytes_total: 5,
                ..JOBS
            },
            "ACC_JOB_STORAGE_FULL",
        ),
    ] {
        let (harness, store) = idle(&settings);
        let job_id = harness.create(&query_body(""));
        let started_at = query_support::received_at();
        let run = JobRun {
            place: JobPlace::Background,
            started_at,
            renewals: 0,
            rows: 0,
            stored_bytes: 5,
        };
        store.set(job_id, JobPhase::Running(run));
        let refused = harness.try_create(&Harness::background(), &query_body(""));
        assert_eq!(refused.unwrap_err(), code);
    }
}

#[test]
fn job_1_4_a_work_place_without_room_ends_the_job() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    let job_id = harness.create(&query_body(""));
    store.full.store(true, Ordering::SeqCst);
    harness.until(|| store.phase(job_id).is_final());
    let job = status(&harness, &Harness::background(), job_id).unwrap();
    assert_eq!(job.state, JobState::Failed);
    assert_eq!(job.error.unwrap()["code"], "ACC_JOB_STORAGE_FULL");
    assert_eq!(harness.kept.kept.lock().unwrap().len(), 0, "no receipt");
}

// Covers: behavior/jobs/background.md#17
#[test]
fn job_2_2a_two_replicas_run_a_job_once() {
    let store = Arc::new(MemoryJobs::default());
    let (one, two) = (replica(&store, &JOBS), replica(&store, &JOBS));
    let job_id = one.create(&query_body(""));
    for _ in 0..200 {
        one.pause(Duration::from_millis(1));
        two.pause(Duration::from_millis(1));
    }
    assert_eq!(store.state(job_id), "succeeded");
    assert_eq!(one.executor.executions() + two.executor.executions(), 1);
}

#[test]
fn job_2_2a_a_replica_runs_no_more_than_its_processes() {
    let (harness, store) = idle(&JobSettings { workers: 1, ..JOBS });
    harness
        .executor
        .set(Behavior::Gated(vec![vec![1]], vec![], None));
    let first = harness.create(&query_body(""));
    harness.clock.advance(Duration::from_millis(1));
    let second = harness.create(&query_body(""));
    harness.start_jobs();
    harness.until(|| harness.executor.executions() == 1);
    harness.pause(Duration::from_millis(50));
    assert_eq!(store.state(first), "running");
    assert_eq!(store.state(second), "queued");
    harness.executor.open_gate();
    harness.until(|| store.state(second) == "succeeded");
}

#[test]
fn job_2_2b_a_full_queue_refuses() {
    let (harness, _) = idle(&JobSettings {
        queue_length: 1,
        queue_wait: Duration::from_secs(40),
        ..JOBS
    });
    harness.create(&query_body(""));
    let (received, caller) = (harness.receive(), Harness::background());
    let body = request(&query_body(""));
    let refused = harness.path.create_job(&received, &caller, &body);
    let refused = harness.runtime.block_on(refused).unwrap_err();
    assert_eq!(refused.code.as_str(), "ACC_LIM_QUEUE_FULL");
    assert_eq!(refused.retry_after_seconds, Some(40));
}

#[test]
fn job_2_2b_a_job_that_waits_too_long_fails_with_only_its_end_record() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JobSettings { workers: 0, ..JOBS });
    let job_id = harness.create(&query_body(""));
    harness.clock.advance(Duration::from_hours(1));
    harness.until(|| !ends(&harness, job_id).is_empty());
    assert_eq!(store.state(job_id), "failed");
    assert_eq!(ends(&harness, job_id), [error(ErrorCode::LimQueueTimeout)]);
    assert_eq!(harness.audit.starts(), 0);
}

/// `store` has a job that the replica which ran it left at `interruptions` interruptions.
fn abandoned(harness: &Harness, store: &MemoryJobs, interruptions: u32) -> RequestId {
    let job_id = harness.create(&query_body(""));
    let started_at = query_support::received_at();
    let run = JobRun {
        place: JobPlace::Background,
        started_at,
        renewals: 3,
        rows: 0,
        stored_bytes: 0,
    };
    store.set(job_id, JobPhase::Running(run));
    let mut jobs = store.jobs.lock().unwrap();
    let record = &mut jobs.get_mut(&job_id).unwrap().0;
    (record.runs, record.interruptions) = (1, interruptions);
    job_id
}

// Covers: behavior/jobs/background.md#6
#[test]
fn job_2_3_the_job_of_a_replica_that_went_down_returns_to_the_queue_once() {
    let (harness, store) = idle(&JOBS);
    let job_id = abandoned(&harness, &store, 0);
    harness.start_jobs();
    harness.pause(Duration::from_millis(50));
    assert_eq!(store.state(job_id), "running", "another replica may run it");
    harness.clock.advance(Duration::from_secs(60));
    harness.until(|| store.state(job_id) == "succeeded");
    assert_eq!(store.jobs.lock().unwrap()[&job_id].0.runs, 2);
    assert_eq!(ends(&harness, job_id), [Status::Ok]);
}

#[test]
fn job_2_3_a_job_interrupted_too_often_fails() {
    let (harness, store) = idle(&JOBS);
    let job_id = abandoned(&harness, &store, 1);
    harness.start_jobs();
    harness.pause(Duration::from_millis(50));
    harness.clock.advance(Duration::from_secs(60));
    harness.until(|| !ends(&harness, job_id).is_empty());
    assert_eq!(store.state(job_id), "failed");
    assert_eq!(ends(&harness, job_id), [error(ErrorCode::JobInterrupted)]);
    assert_eq!(harness.executor.executions(), 0);
}

// Covers: behavior/jobs/background.md#5
#[test]
fn job_2_3a_over_a_local_work_place_every_running_job_was_interrupted() {
    let (harness, store) = idle(&JobSettings {
        one_replica: true,
        ..JOBS
    });
    let job_id = abandoned(&harness, &store, 0);
    harness.start_jobs();
    harness.until(|| store.state(job_id) == "succeeded");
}

// Covers: behavior/jobs/background.md#19
#[test]
fn job_2_3a_a_replica_that_lost_its_job_writes_nothing_of_it() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    harness
        .executor
        .set(Behavior::Gated(vec![vec![1]], vec![vec![2]], None));
    let job_id = harness.create(&query_body(""));
    harness.until(|| harness.executor.executions() == 1);
    let queued = JobPhase::Queued {
        since: query_support::received_at(),
    };
    // Another replica took it back, and a third one runs it.
    store.set(job_id, queued);
    let run = JobRun {
        place: JobPlace::Background,
        started_at: query_support::received_at(),
        renewals: 0,
        rows: 7,
        stored_bytes: 0,
    };
    store.jobs.lock().unwrap().get_mut(&job_id).unwrap().0.runs = 9;
    store.set(job_id, JobPhase::Running(run));
    store.parts.lock().unwrap().insert((job_id, 1, 0), vec![1]);
    store.parts.lock().unwrap().insert((job_id, 9, 0), vec![9]);
    harness.until(|| !ends(&harness, job_id).is_empty());
    assert_eq!(ends(&harness, job_id), [error(ErrorCode::JobInterrupted)]);
    assert!(harness.executor.cancelled.load(Ordering::SeqCst));
    assert_eq!(store.phase(job_id), JobPhase::Running(run));
    // What it had stored leaves, and what the other stores stays.
    harness.until(|| !store.parts.lock().unwrap().contains_key(&(job_id, 1, 0)));
    assert!(store.parts.lock().unwrap().contains_key(&(job_id, 9, 0)));
}

#[test]
fn job_2_3a_a_replica_that_cannot_renew_stops_its_run() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    harness
        .executor
        .set(Behavior::Gated(vec![vec![1]], vec![vec![2]], None));
    let job_id = harness.create(&query_body(""));
    harness.until(|| harness.executor.executions() == 1);
    store.unavailable.store(true, Ordering::SeqCst);
    harness.clock.advance(Duration::from_secs(30));
    harness.until(|| !ends(&harness, job_id).is_empty());
    assert_eq!(ends(&harness, job_id), [error(ErrorCode::JobInterrupted)]);
}

#[test]
fn job_2_3a_a_planned_stop_returns_the_job_to_the_queue_without_counting() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    harness
        .executor
        .set(Behavior::Gated(vec![vec![1]], vec![vec![2]], None));
    let job_id = harness.create(&query_body(""));
    harness.until(|| harness.executor.executions() == 1);
    harness.runtime.block_on(harness.path.stop_jobs());
    assert_eq!(store.state(job_id), "queued");
    assert_eq!(store.jobs.lock().unwrap()[&job_id].0.interruptions, 0);
    let other = replica(&store, &JOBS);
    other.until(|| store.state(job_id) == "succeeded");
}

// Covers: behavior/jobs/background.md#8
#[test]
fn job_2_8_a_creation_with_the_same_key_gives_the_same_job() {
    let (store, keys) = (Arc::new(MemoryJobs::default()), Arc::default());
    let harness = |keys: &Arc<MemoryKeys>| Harness::new().with_jobs(&store, &JOBS).with_keys(keys);
    let (one, two) = (harness(&keys), harness(&keys));
    let body = query_body(r#", "idempotency_key": "report-7""#);
    let first = one.create(&body);
    assert_eq!(one.create(&body), first);
    assert_eq!(two.create(&body), first, "from any replica");
    let other = r#", "idempotency_key": "report-7", "time_zone": "UTC""#;
    let conflict = two.try_create(&Harness::background(), &query_body(other));
    assert_eq!(conflict.unwrap_err(), "ACC_REC_IDEMPOTENCY_CONFLICT");
    assert_eq!(store.jobs.lock().unwrap().len(), 1);
}

#[test]
fn job_3_5_a_queued_job_of_a_withdrawn_publication_fails() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JobSettings { workers: 0, ..JOBS });
    let job_id = harness.create(&query_body(""));
    let manifest = ManifestId::new(MANIFEST).unwrap();
    harness.publication.withdraw(manifest);
    harness.until(|| !ends(&harness, job_id).is_empty());
    let expected = error(ErrorCode::SesPublicationWithdrawn);
    assert_eq!(ends(&harness, job_id), [expected]);
}

// Covers: behavior/jobs/background.md#2
#[test]
fn ses_7_6_a_job_goes_on_whatever_happens_to_its_ticket() {
    let (harness, store) = idle(&JOBS);
    let ticket = query_body(r#", "session": "eyJhbGciOiJFZERTQSJ9.e30.c2lnbmF0dXJl""#);
    let job_id = harness.create(&ticket);
    let asked = harness.runtime.block_on(store.request(job_id));
    let asked = asked.unwrap().unwrap();
    assert!(asked.request.session.is_none(), "the ticket is not kept");
    assert!(asked.pin.session_id.is_some());
}
