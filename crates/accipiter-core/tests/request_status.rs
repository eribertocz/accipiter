//! The status and the cancellation of a request, from the replica that runs it and from any
//! other over the same durable store (API-6, REC-12.2, ERR-1.7).

#![cfg(test)]

mod query_support;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_core::{
    AdminReceived, CancelAnswer, DEFAULT_STATUS_RETENTION, RequestKind, RequestOutcome,
    RequestPlace, RequestState, RequestStatus, ResultItem,
};
use accipiter_ports::{CancelledBy, Identity, LimitRejection, Scope, Status, Subject};
use query_support::{
    Behavior, Harness, TestStatuses, end_outcome, error_code, identity, query_body, request,
};

fn someone(subject: &str, scopes: &[Scope]) -> Identity {
    Identity {
        subject: Subject::new(subject.to_owned()).unwrap(),
        scopes: scopes.iter().copied().collect::<BTreeSet<_>>(),
        ..identity()
    }
}

fn status_of(
    harness: &Harness,
    reader: &Identity,
    requested: &str,
) -> Result<RequestStatus, Box<ErrorDocument>> {
    let reading = harness.receive().request_id;
    harness
        .runtime
        .block_on(harness.path.request_status(reading, reader, requested))
}

/// The request `reading`, which asks to cancel `requested`.
fn cancelling(reading: RequestId, requested: &str) -> AdminReceived {
    AdminReceived {
        request_id: reading,
        action: "cancelRequest",
        target: Some(requested.to_owned()),
    }
}

/// The place of one more request in progress of `harness`.
fn place(harness: &Harness) -> RequestPlace {
    harness.path.enter(RequestKind::Operation).unwrap()
}

#[test]
fn api_6_1_a_request_that_succeeded_reads_its_final_status() {
    let harness = Harness::new();
    let (received, outcome) = harness.run(&query_body(""));
    assert!(outcome.is_ok());
    let status = status_of(&harness, &identity(), &received.request_id.to_string()).unwrap();
    assert_eq!(status.request_id, received.request_id);
    assert_eq!(status.state.name(), "succeeded");
    assert_eq!(status.state.error(), None);
    assert_eq!((status.rows_sent, status.bytes_sent), (3, 24));
}

#[test]
fn api_6_1_a_refused_request_reads_failed_with_its_error() {
    let harness = Harness::new();
    *harness.limits.refusal.lock().unwrap() = Some(LimitRejection::Rate {
        retry_after_seconds: 3,
    });
    let (received, outcome) = harness.run(&query_body(""));
    let refused = outcome.unwrap_err();
    let status = status_of(&harness, &identity(), &received.request_id.to_string()).unwrap();
    assert_eq!(status.state.name(), "failed");
    assert_eq!(status.state.error(), Some(&*refused));
    assert_eq!((status.rows_sent, status.bytes_sent), (0, 0));
}

#[test]
fn api_6_1_the_status_is_written_at_each_stage_and_at_most_every_second() {
    let harness = Harness::new();
    let rows = (0..6).map(|value| vec![value]).collect();
    harness.executor.set(Behavior::Rows(rows));
    let (received, outcome) = harness.run(&query_body(""));
    assert!(outcome.is_ok());
    let writes = harness.statuses.writes.lock().unwrap().clone();
    let states: Vec<_> = writes.iter().map(|status| status.state.name()).collect();
    assert_eq!(states, ["running", "succeeded"], "the clock stood still");
    let last = harness.statuses.status(received.request_id).unwrap();
    assert_eq!(last.rows_sent, 6);
}

// Covers: behavior/limits/lanes-and-fairness.md#14
#[test]
fn lim_11_3_api_6_1_someone_else_and_an_unknown_request_answer_the_same_not_found() {
    let harness = Harness::new();
    let (received, _) = harness.run(&query_body(""));
    let reading = harness.receive().request_id;
    let other = someone("bob", &[Scope::Query]);
    let read = |reader: &Identity, requested: String| {
        harness
            .runtime
            .block_on(harness.path.request_status(reading, reader, &requested))
            .unwrap_err()
    };
    let foreign = read(&other, received.request_id.to_string());
    let unknown = read(
        &identity(),
        "01890a5d-ac96-774b-bcce-b302099a8058".to_owned(),
    );
    let malformed = read(&identity(), "not-an-identifier".to_owned());
    assert_eq!(foreign.code.as_str(), "ACC_REC_REQUEST_NOT_FOUND");
    assert_eq!(foreign, unknown);
    assert_eq!(foreign, malformed);
}

#[test]
fn api_6_2_two_replicas_read_and_cancel_from_the_one_that_does_not_run_it() {
    let statuses = Arc::new(TestStatuses::default());
    let running = Harness::with_statuses(Arc::clone(&statuses));
    let other = Harness::with_statuses(Arc::clone(&statuses));
    running.executor.set(Behavior::UntilCancelled);
    let received = running.receive();
    let requested = received.request_id.to_string();
    let reading = other.receive().request_id;
    let (seen, answer, rest) = running.runtime.block_on(async {
        let mut stream = running
            .path
            .query(&received, &identity(), &request(&query_body("")))
            .await
            .unwrap();
        let first = stream.next().await;
        assert!(matches!(first, Some(ResultItem::Batch(_))));
        let seen = other
            .path
            .request_status(reading, &identity(), &requested)
            .await
            .unwrap();
        let cancelling = cancelling(reading, &requested);
        let (owner, place) = (identity(), place(&other));
        let answer = other.path.cancel_request(&cancelling, &owner, &place);
        let answer = answer.await.unwrap();
        (seen, answer, query_support::drain(stream).await)
    });
    running.settle();
    assert_eq!(seen.state, RequestState::Running);
    assert!(
        matches!(answer, (CancelledBy::Client, CancelAnswer::Requested(status)) if status.state == RequestState::Running)
    );
    assert_eq!(error_code(&rest).as_deref(), Some("ACC_REC_CANCELLED"));
    assert!(running.executor.cancelled.load(Ordering::SeqCst));
    let end = end_outcome(&running.audit.events()).unwrap().status.clone();
    assert!(matches!(
        end,
        Status::Cancelled {
            by: CancelledBy::Client,
            ..
        }
    ));
    let after = status_of(&other, &identity(), &requested).unwrap();
    assert_eq!(after.state.name(), "cancelled");
    assert_eq!(
        after.state.error().unwrap().code.as_str(),
        "ACC_REC_CANCELLED"
    );
}

#[test]
fn lim_8_1_api_6_2_an_operator_cancels_any_request_and_is_recorded() {
    let harness = Harness::new();
    harness.executor.set(Behavior::UntilCancelled);
    let received = harness.receive();
    let requested = received.request_id.to_string();
    let reading = harness.receive().request_id;
    let operator = someone("olga", &[Scope::Query, Scope::Operate]);
    let stranger = someone("bob", &[Scope::Query]);
    let (refused, rest) = harness.runtime.block_on(async {
        let mut stream = harness
            .path
            .query(&received, &identity(), &request(&query_body("")))
            .await
            .unwrap();
        stream.next().await;
        let refused = harness
            .path
            .cancel_request(
                &cancelling(reading, &requested),
                &stranger,
                &place(&harness),
            )
            .await
            .unwrap_err();
        harness
            .path
            .cancel_request(
                &cancelling(reading, &requested),
                &operator,
                &place(&harness),
            )
            .await
            .unwrap();
        (refused, query_support::drain(stream).await)
    });
    harness.settle();
    assert_eq!(refused.code.as_str(), "ACC_REC_REQUEST_NOT_FOUND");
    assert_eq!(error_code(&rest).as_deref(), Some("ACC_REC_CANCELLED"));
    let end = end_outcome(&harness.audit.events()).unwrap().status.clone();
    assert!(matches!(
        end,
        Status::Cancelled {
            by: CancelledBy::Operator,
            ..
        }
    ));
}

#[test]
fn api_6_2_a_request_that_already_ended_answers_its_final_status_unchanged() {
    let harness = Harness::new();
    let (received, _) = harness.run(&query_body(""));
    let requested = received.request_id.to_string();
    let reading = harness.receive().request_id;
    let before = status_of(&harness, &identity(), &requested).unwrap();
    let answer = harness
        .runtime
        .block_on(harness.path.cancel_request(
            &cancelling(reading, &requested),
            &identity(),
            &place(&harness),
        ))
        .unwrap();
    let ended = CancelAnswer::AlreadyEnded(before.clone());
    assert_eq!(answer, (CancelledBy::Client, ended));
    assert!(harness.statuses.marks.lock().unwrap().is_empty());
    assert_eq!(
        status_of(&harness, &identity(), &requested).unwrap(),
        before
    );
}

#[test]
fn api_6_3_closing_the_connection_cancels_and_the_status_reads_cancelled() {
    let harness = Harness::new();
    harness.executor.set(Behavior::UntilCancelled);
    let received = harness.receive();
    harness.runtime.block_on(async {
        let mut stream = harness
            .path
            .query(&received, &identity(), &request(&query_body("")))
            .await
            .unwrap();
        stream.next().await;
        drop(stream);
    });
    harness.settle();
    let status = status_of(&harness, &identity(), &received.request_id.to_string()).unwrap();
    assert_eq!(status.state.name(), "cancelled");
    assert!(matches!(
        status.state,
        RequestState::Ended {
            outcome: RequestOutcome::Cancelled(_),
            ..
        }
    ));
    assert_eq!(status.rows_sent, 1);
}

#[test]
fn api_6_4_the_status_is_kept_15_minutes_after_the_request_ends() {
    let harness = Harness::new();
    let (received, _) = harness.run(&query_body(""));
    let requested = received.request_id.to_string();
    harness.clock.advance(
        DEFAULT_STATUS_RETENTION
            .checked_sub(Duration::from_nanos(1))
            .unwrap(),
    );
    assert!(status_of(&harness, &identity(), &requested).is_ok());
    harness.clock.advance(Duration::from_nanos(1));
    let expired = status_of(&harness, &identity(), &requested).unwrap_err();
    assert_eq!(expired.code.as_str(), "ACC_REC_REQUEST_NOT_FOUND");
}

#[test]
fn api_6_1_without_the_store_of_statuses_none_is_read_nor_cancelled() {
    let harness = Harness::new();
    harness.executor.set(query_support::Behavior::Gated(
        vec![vec![1]],
        vec![vec![2]],
        None,
    ));
    let (received, caller) = (harness.receive(), identity());
    let requested = received.request_id.to_string();
    let body = query_support::request(&query_body(""));
    let started = harness.path.query(&received, &caller, &body);
    let stream = harness.runtime.block_on(started).unwrap();
    let cancel = || {
        let asked = cancelling(harness.receive().request_id, &requested);
        let place = place(&harness);
        let answer = harness.path.cancel_request(&asked, &caller, &place);
        harness.runtime.block_on(answer).unwrap_err()
    };
    harness.statuses.unmarkable.store(true, Ordering::SeqCst);
    assert_eq!(cancel().code.as_str(), "ACC_OPS_STORAGE_UNAVAILABLE");
    harness.statuses.unreadable.store(true, Ordering::SeqCst);
    assert_eq!(cancel().code.as_str(), "ACC_OPS_STORAGE_UNAVAILABLE");
    let read = status_of(&harness, &caller, &requested).unwrap_err();
    assert_eq!(read.code.as_str(), "ACC_OPS_STORAGE_UNAVAILABLE");
    harness.executor.open_gate();
    harness.runtime.block_on(query_support::drain(stream));
}
