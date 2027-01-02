//! A query that goes on as a job when it reaches the timeout of its lane (REC-8.4, JOB-4.3).

#![cfg(test)]

mod query_support;

use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ExecutionCode;
use accipiter_core::{JobSettings, Received, ResultItem, ResultStream};
use accipiter_ports::{AuditEvent, ExecutionFailure, Identity, Status};
use query_support::{
    Behavior, Harness, JOBS, MemoryJobs, MemoryKeys, drain, error_code, identity, query_body,
    request,
};

const ALLOWED: &str = r#", "allow_background": true"#;

/// A replica that takes jobs, whose first execution reaches the timeout of its lane after `rows`.
fn timing_out(rows: Vec<Vec<i64>>) -> (Harness, Arc<MemoryJobs>) {
    with_settings(rows, &JOBS)
}

fn with_settings(rows: Vec<Vec<i64>>, settings: &JobSettings) -> (Harness, Arc<MemoryJobs>) {
    let store = Arc::new(MemoryJobs::default());
    let harness = Harness::new().with_jobs(&store, settings);
    let timeout = ExecutionFailure::Execution(ExecutionCode::TimeLimitExceeded);
    let first = Behavior::Fail(rows, timeout);
    harness.executor.sequence.lock().unwrap().push_back(first);
    (harness, store)
}

/// Starts `body` as `caller` at a door that answers jobs.
fn start(harness: &Harness, caller: &Identity, body: &str) -> (Received, ResultStream) {
    let received = harness.receive().taking_jobs();
    let body = request(body);
    let started = harness.path.query(&received, caller, &body);
    let stream = harness.runtime.block_on(started).unwrap();
    (received, stream)
}

/// The answer of `body` to `caller`.
fn answer(harness: &Harness, caller: &Identity, body: &str) -> (Received, Vec<ResultItem>) {
    let (received, stream) = start(harness, caller, body);
    (received, harness.runtime.block_on(drain(stream)))
}

/// The statuses of the records of `request_id`: `None` for a start record.
fn records(harness: &Harness, request_id: RequestId) -> Vec<Option<Status>> {
    let events = harness.audit.events();
    let records = events.iter().filter_map(|event| match event {
        AuditEvent::RequestStart(start) if start.context.request_id == request_id => Some(None),
        AuditEvent::RequestEnd(end) if end.context.request_id == request_id => {
            Some(Some(end.status.clone()))
        }
        _ => None,
    });
    records.collect()
}

// Covers: behavior/jobs/background.md#14
#[test]
fn job_4_3_a_query_that_reaches_its_timeout_goes_on_as_the_job_of_its_identifier() {
    let (harness, store) = timing_out(vec![]);
    let (received, items) = answer(&harness, &Harness::background(), &query_body(ALLOWED));
    let [ResultItem::Moved(job)] = items.as_slice() else {
        panic!("{items:?}");
    };
    assert_eq!(job.job_id.as_str(), received.request_id.to_string());
    assert!(format!("{items:?}").contains(job.job_id.as_str()));
    harness.start_jobs();
    harness.until(|| store.state(received.request_id) == "succeeded");
    let timeout = Status::Error {
        code: ExecutionCode::TimeLimitExceeded.text().into(),
    };
    assert_eq!(
        records(&harness, received.request_id),
        [None, Some(timeout), None, Some(Status::Ok)]
    );
    let seen = harness.compiler.seen.lock().unwrap();
    assert_eq!(seen[0].reference_time, seen[1].reference_time);
}

#[test]
fn rec_8_4_batches_that_did_not_leave_do_not_keep_a_query() {
    let (harness, _) = timing_out(vec![vec![1, 2]]);
    let (_, items) = answer(&harness, &Harness::background(), &query_body(ALLOWED));
    assert!(
        matches!(items.last(), Some(ResultItem::Moved(_))),
        "{items:?}"
    );
}

// Covers: behavior/jobs/background.md#22
#[test]
fn job_4_3a_a_query_whose_answer_began_ends_with_its_timeout() {
    let (harness, store) = timing_out(vec![vec![1]]);
    harness.executor.sequence.lock().unwrap().clear();
    let timeout = ExecutionFailure::Execution(ExecutionCode::TimeLimitExceeded);
    let gated = Behavior::Gated(vec![vec![1]], vec![], Some(timeout));
    harness.executor.set(gated);
    let (_, mut stream) = start(&harness, &Harness::background(), &query_body(ALLOWED));
    let items = harness.runtime.block_on(async {
        assert!(matches!(stream.next().await, Some(ResultItem::Batch(_))));
        assert!(stream.leave());
        harness.executor.open_gate();
        drain(stream).await
    });
    let code = error_code(&items).unwrap();
    assert_eq!(code, ExecutionCode::TimeLimitExceeded.text());
    assert_eq!(store.jobs.lock().unwrap().len(), 0);
}

// Covers: behavior/request-path.md#29
#[test]
fn rec_8_4_a_query_moves_only_when_it_asks_it_and_its_user_and_its_door_can() {
    let background = Harness::background();
    for (caller, body) in [(&background, ""), (&identity(), ALLOWED)] {
        let (harness, store) = timing_out(vec![]);
        let (_, items) = answer(&harness, caller, &query_body(body));
        let code = error_code(&items).unwrap();
        assert_eq!(code, ExecutionCode::TimeLimitExceeded.text());
        assert_eq!(store.jobs.lock().unwrap().len(), 0);
    }
    let (harness, _) = timing_out(vec![]);
    let received = harness.receive();
    let body = request(&query_body(ALLOWED));
    let items = harness.runtime.block_on(async {
        let stream = harness.path.query(&received, &background, &body).await;
        drain(stream.unwrap()).await
    });
    assert!(error_code(&items).is_some(), "its door answers no job");
}

#[test]
fn job_4_3a_a_job_that_cannot_be_created_leaves_the_timeout() {
    let settings = JobSettings {
        queue_length: 0,
        ..JOBS
    };
    let (harness, _) = with_settings(vec![], &settings);
    let (received, items) = answer(&harness, &Harness::background(), &query_body(ALLOWED));
    let code = error_code(&items).unwrap();
    assert_eq!(code, ExecutionCode::TimeLimitExceeded.text());
    assert_eq!(records(&harness, received.request_id).len(), 2);
}

#[test]
fn rec_10_3a_a_retry_of_a_query_that_moved_gives_its_job() {
    let keys = Arc::new(MemoryKeys::default());
    let (harness, _) = timing_out(vec![]);
    let harness = harness.with_keys(&keys);
    let body = query_body(r#", "allow_background": true, "idempotency_key": "k""#);
    let (received, _) = answer(&harness, &Harness::background(), &body);
    let (_, items) = answer(&harness, &Harness::background(), &body);
    let [ResultItem::Moved(job)] = items.as_slice() else {
        panic!("{items:?}");
    };
    assert_eq!(job.job_id.as_str(), received.request_id.to_string());
    harness.pause(Duration::from_millis(5));
    assert_eq!(harness.audit.starts(), 1);
}
