//! An answer that streams the progress of its call: how it is counted, what becomes of it when its
//! client takes nothing or goes away, and its own time limit (OPS-5.4, LIM-7.3, LIM-10.1).

#![cfg(test)]

mod common;

use std::sync::atomic::Ordering;
use std::time::Duration;

use accipiter_contracts::codes::ExecutionCode;
use accipiter_core::ClientLimits;
use accipiter_core::interfaces::{AuditEvent, CancelledBy, ExecutionFailure, Status};
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use common::counts::Counts;
use common::memory::{Door, paused};
use common::*;
use hyper::body::Incoming;
use hyper::client::conn::http2::SendRequest;
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde_json::json;

/// The window of a client that takes everything, and that of one that takes nothing.
const OPEN: u32 = 1 << 16;
const SHUT: u32 = 0;

/// A door whose replica has one place for requests in progress.
#[cfg(test)]
async fn one_place() -> Door {
    let limits = ClientLimits {
        max_in_flight_requests: 1,
        ..ClientLimits::default()
    };
    Door::open(limits).await
}

/// An HTTP/2 connection to `door`, each of whose streams takes `window` bytes.
#[cfg(test)]
async fn http2(door: &Door, window: u32) -> SendRequest<String> {
    let mut client = hyper::client::conn::http2::Builder::new(TokioExecutor::new());
    let client = client.initial_stream_window_size(window);
    let (sender, connection) = client
        .handshake(TokioIo::new(door.connect()))
        .await
        .unwrap();
    tokio::spawn(connection);
    sender
}

/// `ask`, which asks for its progress in a stream of events.
#[cfg(test)]
fn with_progress(ask: Ask) -> Ask {
    ask.with_meta("progressToken", Some(json!("t")))
        .with_header("accept", "application/json, text/event-stream")
}

/// The request of `ask` over HTTP/2.
#[cfg(test)]
fn over_http_2(ask: &Ask) -> Request<String> {
    let mut request = ask.request();
    *request.uri_mut() = "http://accipiter.test.example/mcp".parse().unwrap();
    request.headers_mut().remove("host");
    request
}

/// The answer to a call of `query` that asks for its progress, once its stream began.
#[cfg(test)]
async fn streaming(door: &Door, sender: &mut SendRequest<String>) -> hyper::Response<Incoming> {
    let ask = Ask::call("query", json!({"sql": "SELECT n FROM orders"}));
    let request = over_http_2(&with_progress(ask));
    let asked = tokio::spawn(sender.send_request(request));
    door.pass(6).await;
    let response = asked.await.unwrap().unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    response
}

/// Whether `door` has no place for a request.
#[cfg(test)]
async fn is_full(door: &Door) -> bool {
    let mut sender = http2(door, OPEN).await;
    let request = over_http_2(&Ask::new("server/discover", json!({})));
    let status = sender.send_request(request).await.unwrap().status();
    status == StatusCode::SERVICE_UNAVAILABLE
}

/// How each request of `door` ended, by its records.
#[cfg(test)]
fn ends(door: &Door) -> Vec<Status> {
    let events = door.data.audit.events();
    let ends = events.into_iter().filter_map(|event| match event {
        AuditEvent::RequestEnd(end) => Some(end.status),
        _ => None,
    });
    ends.collect()
}

/// Waits, outside the paused clock, until a request of `door` ended.
#[cfg(test)]
async fn ended(door: &Door) -> Status {
    for _ in 0..2_000 {
        if let Some(end) = ends(door).pop() {
            return end;
        }
        std::thread::sleep(Duration::from_millis(5));
        tokio::task::yield_now().await;
    }
    panic!("the request goes on");
}

#[cfg(test)]
fn cancelled(code: &'static str, by: CancelledBy) -> Status {
    Status::Cancelled {
        code: code.into(),
        by,
    }
}

#[test]
fn ops_5_4_a_streamed_call_counts_when_it_ends_with_the_class_of_its_end() {
    paused().block_on(async {
        let (counts, _guard) = Counts::start();
        let door = one_place().await;
        let failure = ExecutionFailure::Execution(ExecutionCode::TimeLimitExceeded);
        door.data.set(Behavior::FailOnceReleased(failure));
        let mut sender = http2(&door, OPEN).await;
        let response = streaming(&door, &mut sender).await;
        assert_eq!(counts.outcomes(), Vec::<String>::new(), "it goes on");
        door.data.executor.released.store(true, Ordering::SeqCst);
        ended(&door).await;
        let body = to_bytes(Body::new(response.into_body()), usize::MAX);
        let body = String::from_utf8(body.await.unwrap().to_vec()).unwrap();
        assert!(body.contains(r#""isError":true"#), "{body}");
        let counted = ("agents".to_owned(), "timeout".to_owned());
        assert_eq!(counts.seen(), [counted]);
    });
}

#[test]
fn ops_5_4_a_client_that_leaves_a_call_counts_once() {
    paused().block_on(async {
        for streams in [true, false] {
            let (counts, _guard) = Counts::start();
            let door = one_place().await;
            door.data.set(Behavior::UntilCancelled);
            let ask = Ask::call("query", json!({"sql": "SELECT n FROM orders"}));
            let ask = if streams { with_progress(ask) } else { ask };
            // Over HTTP/1.1, whose client leaves by closing its connection.
            let (mut sender, connection) =
                hyper::client::conn::http1::handshake(TokioIo::new(door.connect()))
                    .await
                    .unwrap();
            let open = tokio::spawn(connection);
            let asked = tokio::spawn(sender.send_request(ask.request()));
            door.pass(6).await;
            assert_eq!(asked.is_finished(), streams);
            assert_eq!(counts.outcomes(), Vec::<String>::new());
            open.abort();
            let end = ended(&door).await;
            assert_eq!(end, cancelled("ACC_REC_CANCELLED", CancelledBy::Client));
            door.pass(1).await;
            let counted = ("agents".to_owned(), "cancelled".to_owned());
            assert_eq!(counts.seen(), [counted], "streams: {streams}");
            assert!(!is_full(&door).await);
        }
    });
}

#[test]
fn lim_7_3_a_client_that_stops_taking_the_progress_is_cancelled_by_the_limit() {
    paused().block_on(async {
        let (counts, _guard) = Counts::start();
        let door = one_place().await;
        door.data.set(Behavior::UntilCancelled);
        let mut sender = http2(&door, SHUT).await;
        let response = streaming(&door, &mut sender).await;
        door.pass(50).await;
        assert_eq!(ends(&door), [], "cancelled early");
        assert!(is_full(&door).await, "its place is held");
        door.pass(12).await;
        let end = ended(&door).await;
        assert_eq!(end, cancelled("ACC_LIM_SLOW_CLIENT", CancelledBy::Limit));
        assert!(!is_full(&door).await, "its place was not given back");
        let outcomes = counts.outcomes();
        let ended: Vec<_> = outcomes.iter().filter(|end| *end == "cancelled").collect();
        assert_eq!(ended.len(), 1, "{outcomes:?}");
        drop(response);
    });
}

#[test]
fn lim_7_3_the_time_limit_of_a_call_holds_while_its_client_takes_nothing() {
    paused().block_on(async {
        let (counts, _guard) = Counts::start();
        let door = one_place().await;
        let failure = ExecutionFailure::Execution(ExecutionCode::TimeLimitExceeded);
        door.data.set(Behavior::FailOnceReleased(failure));
        let mut sender = http2(&door, SHUT).await;
        let response = streaming(&door, &mut sender).await;
        door.pass(12).await;
        door.data.executor.released.store(true, Ordering::SeqCst);
        let end = ended(&door).await;
        assert!(matches!(end, Status::Error { .. }), "{end:?}");
        door.pass(1).await;
        assert_eq!(counts.outcomes(), ["timeout"]);
        // What is left of the answer is given up like that of any other one.
        door.pass(50).await;
        assert!(!is_full(&door).await, "its place was not given back");
        assert_eq!(ends(&door).len(), 1);
        drop(response);
    });
}
