//! The batches: several requests at once, each on its own, whose results wait for some minutes
//! (API-5).

#![cfg(test)]

mod query_support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::request::Request;
use accipiter_core::{
    AdminReceived, CancelAnswer, Collected, Collecting, JobSettings, RequestKind, ResultItem,
};
use accipiter_ports::{
    AuditEvent, ExecutionFailure, Identity, JobPhase, LimitRejection, ManifestId, RequestState,
    SessionRefusal, Status,
};
use arrow::array::RecordBatch;
use query_support::{
    Behavior, Harness, JOBS, MANIFEST, MemoryJobs, batches, ends, identity, query_body, receipt,
    replica, request, someone, status,
};

/// The identifiers of a batch of `requests` of `caller` on `harness`.
fn create_as(
    harness: &Harness,
    caller: &Identity,
    requests: Vec<Request>,
) -> Result<Vec<RequestId>, String> {
    let received = harness.receive();
    let created = harness.path.create_batch(&received, caller, requests);
    let created = harness.runtime.block_on(created);
    created.map_err(|error| error.code.as_str().to_owned())
}

/// The identifiers of a batch of `count` equal requests.
fn create(harness: &Harness, count: usize) -> Vec<RequestId> {
    let requests = vec![request(&query_body("")); count];
    create_as(harness, &identity(), requests).unwrap()
}

/// What is collected of `request_id`.
fn collect(
    harness: &Harness,
    request_id: RequestId,
) -> Result<(Collected, Vec<ResultItem>), String> {
    harness.collect_of(&identity(), request_id, Collecting::Batch)
}

/// The state of `request_id` as its user reads it.
fn state(harness: &Harness, request_id: RequestId) -> RequestState {
    let (reading, requested) = (harness.receive().request_id, request_id.to_string());
    let caller = identity();
    let read = harness.path.request_status(reading, &caller, &requested);
    harness.runtime.block_on(read).unwrap().state
}

/// Cancels `request_id`, which did not end, as its user; its state then.
fn cancel(harness: &Harness, request_id: RequestId) -> RequestState {
    let cancelling = AdminReceived {
        request_id: harness.receive().request_id,
        action: "cancelRequest",
        target: Some(request_id.to_string()),
    };
    let place = harness.path.enter(RequestKind::Operation).unwrap();
    let caller = identity();
    let cancelled = harness.path.cancel_request(&cancelling, &caller, &place);
    let (_, answer) = harness.runtime.block_on(cancelled).unwrap();
    let CancelAnswer::Requested(status) = answer else {
        panic!("it had not ended");
    };
    status.state
}

/// The rows of `items`.
fn rows(items: &[ResultItem]) -> usize {
    let batches = batches(items).into_iter();
    batches.map(RecordBatch::num_rows).sum()
}

// Covers: doors/api/batch.md#1
#[test]
fn api_5_2_the_failure_of_one_request_is_of_that_one_alone() {
    let store = Arc::new(MemoryJobs::default());
    let harness = Harness::new().with_jobs(&store, &JOBS);
    let failure = ExecutionFailure::Accipiter(ErrorCode::ExdEngineError);
    let fails = Behavior::Fail(vec![], failure);
    harness.executor.sequence.lock().unwrap().push_back(fails);
    harness.start_jobs();
    let created = create(&harness, 8);
    let results: Vec<_> = created.iter().map(|one| collect(&harness, *one)).collect();
    let failed: Vec<_> = results.iter().filter_map(|it| it.as_ref().err()).collect();
    assert_eq!(failed, ["ACC_EXD_ENGINE_ERROR"]);
    for (_, items) in results.iter().flatten() {
        assert_eq!(rows(items), 3);
        assert!(receipt(items).is_some());
    }
    let mut receipts = 0;
    for request_id in created {
        assert_eq!(ends(&harness, request_id).len(), 1);
        let kept = harness.kept.kept.lock().unwrap();
        receipts += kept.iter().filter(|(id, _, _)| *id == request_id).count();
    }
    assert_eq!(receipts, 7);
}

#[test]
fn api_5_2_a_request_that_cannot_be_pinned_keeps_its_error() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    let expired = SessionRefusal::of(ErrorCode::SesTicketInvalid);
    *harness.sessions.pinned.lock().unwrap() = Err(expired.into());
    let ticket = r#", "session": "eyJhbGciOiJFZERTQSJ9.e30.c2lnbmF0dXJl""#;
    let requests = vec![request(&query_body("")), request(&query_body(ticket))];
    let created = create_as(&harness, &identity(), requests).unwrap();
    assert!(collect(&harness, created[0]).is_ok());
    let refused = collect(&harness, created[1]).unwrap_err();
    assert_eq!(state(&harness, created[1]).name(), "failed");
    let [Status::Error { code }] = &ends(&harness, created[1])[..] else {
        panic!("it has one end record");
    };
    assert_eq!(*code, refused);
    assert_eq!(refused, "ACC_SES_TICKET_INVALID");
}

// Covers: doors/api/batch.md#3
#[test]
fn api_5_4_only_who_made_a_batch_collects_it() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    let request_id = create(&harness, 1)[0];
    let other = harness.collect_of(&someone("other"), request_id, Collecting::Batch);
    assert_eq!(other.unwrap_err(), "ACC_REC_REQUEST_NOT_FOUND");
    assert!(collect(&harness, request_id).is_ok());
    // It is no job, and a job is no request of a batch.
    let caller = Harness::background();
    let job = status(&harness, &caller, request_id).unwrap_err();
    assert_eq!(job, "ACC_JOB_NOT_FOUND");
    let listing = harness.receive();
    let listed = harness.path.list_jobs(&listing, &caller);
    let listed = harness.runtime.block_on(listed).unwrap();
    assert_eq!(listed.len(), 0);
    let job_id = harness.create(&query_body(""));
    harness.until(|| store.state(job_id) == "succeeded");
    let refused = harness.collect_of(&caller, job_id, Collecting::Batch);
    assert_eq!(refused.unwrap_err(), "ACC_REC_REQUEST_NOT_FOUND");
}

// Covers: doors/api/batch.md#4
#[test]
fn api_5_1a_a_batch_waits_for_the_simultaneous_requests_of_its_user() {
    let store = Arc::new(MemoryJobs::default());
    let harness = Harness::new().with_jobs(&store, &JOBS);
    *harness.limits.simultaneous.lock().unwrap() = Some(8);
    harness
        .executor
        .set(Behavior::Gated(vec![vec![1]], vec![], None));
    harness.start_jobs();
    let created = create(&harness, 30);
    harness.until(|| harness.executor.executions() == 8);
    harness.pause(Duration::from_millis(50));
    assert_eq!(harness.executor.executions(), 8);
    harness.executor.open_gate();
    harness.until(|| created.iter().all(|one| store.phase(*one).is_final()));
    assert!(created.iter().all(|one| store.state(*one) == "succeeded"));
    let (_, most) = *harness.limits.simultaneous_now.lock().unwrap();
    assert_eq!(most, 8);
    assert_eq!(harness.executor.executions(), 30);
}

// Covers: doors/api/batch.md#5
#[test]
fn api_5_1a_a_batch_that_does_not_fit_in_the_minute_is_rejected_whole() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    let rate = LimitRejection::Rate {
        retry_after_seconds: 3,
    };
    *harness.limits.lists_refusal.lock().unwrap() = Some(rate);
    let requests = vec![request(&query_body("")); 5];
    let refused = create_as(&harness, &identity(), requests).unwrap_err();
    assert_eq!(refused, "ACC_LIM_RATE");
    assert_eq!(*harness.limits.lists.lock().unwrap(), [4]);
    harness.pause(Duration::from_millis(50));
    assert_eq!(harness.executor.executions(), 0);
    assert!(store.jobs.lock().unwrap().is_empty());
    let events = harness.audit.events();
    assert!(matches!(events.as_slice(), [AuditEvent::RequestEnd(_)]));
}

// Covers: doors/api/batch.md#6
#[test]
fn api_5_3_any_replica_gives_the_result_of_a_batch() {
    let store = Arc::new(MemoryJobs::default());
    let first = replica(&store, &JOBS);
    let second = Harness::new().with_jobs(&store, &JOBS);
    let request_id = create(&first, 1)[0];
    first.until(|| store.state(request_id) == "succeeded");
    let (_, there) = collect(&second, request_id).unwrap();
    let (_, here) = collect(&first, request_id).unwrap();
    assert_eq!(batches(&there), batches(&here));
    assert_eq!(rows(&there), 3);
}

#[test]
fn api_5_3_a_result_is_waited_for_at_most_the_time_of_the_lane() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    harness
        .executor
        .set(Behavior::Gated(vec![vec![1]], vec![], None));
    let request_id = create(&harness, 1)[0];
    harness.until(|| harness.executor.executions() == 1);
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(50));
            harness.clock.advance(Duration::from_secs(10));
        });
        let refused = collect(&harness, request_id).unwrap_err();
        assert_eq!(refused, "ACC_JOB_NOT_READY");
        waiting.join().unwrap();
    });
    harness.executor.open_gate();
    assert!(collect(&harness, request_id).is_ok());
}

#[test]
fn api_5_4_a_result_is_discarded_five_minutes_after_its_end() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    let request_id = create(&harness, 1)[0];
    harness.until(|| store.state(request_id) == "succeeded");
    harness.clock.advance(Duration::from_secs(299));
    assert!(collect(&harness, request_id).is_ok());
    harness.clock.advance(Duration::from_secs(1));
    let refused = collect(&harness, request_id).unwrap_err();
    assert_eq!(refused, "ACC_REC_REQUEST_NOT_FOUND");
    // Once nobody can be reading it.
    harness.clock.advance(Duration::from_mins(5));
    harness.until(|| store.jobs.lock().unwrap().is_empty());
    assert!(store.parts.lock().unwrap().is_empty());
}

#[test]
fn job_3_5_the_result_of_a_withdrawn_publication_is_removed_at_once() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    let request_id = create(&harness, 1)[0];
    harness.until(|| store.state(request_id) == "succeeded");
    assert!(collect(&harness, request_id).is_ok());
    let manifest = ManifestId::new(MANIFEST).unwrap();
    harness.publication.withdraw(manifest);
    harness.until(|| store.parts.lock().unwrap().is_empty());
    let refused = collect(&harness, request_id).unwrap_err();
    assert_eq!(refused, ErrorCode::SesPublicationWithdrawn.text());
    harness.clock.advance(Duration::from_mins(5));
    harness.until(|| store.jobs.lock().unwrap().is_empty());
}

#[test]
fn job_3_2_a_result_of_a_batch_has_the_permissions_of_its_moment() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    let request_id = create(&harness, 1)[0];
    harness.until(|| store.state(request_id) == "succeeded");
    *harness.compiler.cache_key.lock().unwrap() = Some("c".repeat(64));
    for _ in 0..2 {
        let refused = collect(&harness, request_id).unwrap_err();
        assert_eq!(refused, "ACC_JOB_PERMISSIONS_CHANGED");
    }
    assert!(store.parts.lock().unwrap().is_empty());
}

#[test]
fn job_1_4_a_batch_without_room_for_its_results_is_rejected_whole() {
    let store = Arc::new(MemoryJobs::default());
    let settings = JobSettings {
        max_stored_bytes_per_user: 1,
        queue_length: 0,
        ..JOBS
    };
    let harness = replica(&store, &settings);
    // The queue of the lane `background` is not its.
    let created = create(&harness, 1);
    harness.until(|| store.phase(created[0]).is_final());
    let JobPhase::Stopped { error, .. } = store.phase(created[0]) else {
        panic!("its result has no room");
    };
    assert_eq!(error.code.as_str(), "ACC_JOB_USER_QUOTA");
}

#[test]
fn job_1_6_without_jobs_a_batch_is_refused() {
    let requests = vec![request(&query_body(""))];
    let refused = create_as(&Harness::new(), &identity(), requests).unwrap_err();
    assert_eq!(refused, "ACC_JOB_NOT_ENABLED");
}

#[test]
fn api_5_1_a_batch_that_the_store_does_not_take_leaves_nothing() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    store.full.store(true, Ordering::SeqCst);
    let requests = vec![request(&query_body("")); 3];
    let refused = create_as(&harness, &identity(), requests).unwrap_err();
    assert_eq!(refused, "ACC_JOB_STORAGE_FULL");
    assert!(store.jobs.lock().unwrap().is_empty());
    assert_eq!(harness.executor.executions(), 0);
}

#[test]
fn api_5_2_a_request_that_cannot_be_read_again_fails_alone() {
    let store = Arc::new(MemoryJobs::default());
    let harness = Harness::new().with_jobs(&store, &JOBS);
    let request_id = create(&harness, 1)[0];
    store.without_requests.store(true, Ordering::SeqCst);
    harness.start_jobs();
    harness.until(|| store.phase(request_id).is_final());
    assert_eq!(store.state(request_id), "failed");
    assert_eq!(harness.executor.executions(), 0);
}

#[test]
fn api_5_3_who_collects_waits_for_a_simultaneous_request_of_its_own() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    let request_id = create(&harness, 1)[0];
    harness.until(|| store.state(request_id) == "succeeded");
    *harness.limits.simultaneous.lock().unwrap() = Some(0);
    std::thread::scope(|scope| {
        let freeing = scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(50));
            *harness.limits.simultaneous.lock().unwrap() = Some(1);
        });
        assert!(collect(&harness, request_id).is_ok());
        freeing.join().unwrap();
    });
}

#[test]
fn api_6_2_a_request_that_waits_is_cancelled_at_once() {
    let store = Arc::new(MemoryJobs::default());
    let harness = Harness::new().with_jobs(&store, &JOBS);
    let request_id = create(&harness, 1)[0];
    assert_eq!(state(&harness, request_id).name(), "queued");
    assert_eq!(cancel(&harness, request_id).name(), "cancelled");
    assert!(matches!(
        ends(&harness, request_id)[..],
        [Status::Cancelled { .. }]
    ));
    harness.start_jobs();
    harness.pause(Duration::from_millis(50));
    assert_eq!(harness.executor.executions(), 0);
    let refused = collect(&harness, request_id).unwrap_err();
    assert_eq!(refused, "ACC_REC_CANCELLED");
}

#[test]
fn api_6_2_a_request_that_runs_is_cancelled() {
    let store = Arc::new(MemoryJobs::default());
    let harness = replica(&store, &JOBS);
    harness.executor.set(Behavior::UntilCancelled);
    let request_id = create(&harness, 1)[0];
    harness.until(|| harness.executor.executions() == 1);
    cancel(&harness, request_id);
    harness.until(|| store.phase(request_id).is_final());
    assert!(harness.executor.cancelled.load(Ordering::SeqCst));
    let refused = collect(&harness, request_id).unwrap_err();
    assert_eq!(refused, "ACC_REC_CANCELLED");
}

#[test]
fn job_2_3a_a_batch_survives_the_replica_that_stops() {
    let store = Arc::new(MemoryJobs::default());
    let first = replica(&store, &JOBS);
    first
        .executor
        .set(Behavior::Gated(vec![vec![1]], vec![], None));
    let request_id = create(&first, 1)[0];
    first.until(|| first.executor.executions() == 1);
    first.runtime.block_on(first.path.stop_jobs());
    assert_eq!(store.state(request_id), "queued");
    let second = replica(&store, &JOBS);
    assert!(collect(&second, request_id).is_ok());
    assert_eq!(second.executor.executions(), 1);
    assert_eq!(second.limits.released.load(Ordering::SeqCst), 2);
}
