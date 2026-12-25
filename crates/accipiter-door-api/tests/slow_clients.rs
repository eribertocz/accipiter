//! LIM-7.3: a client that takes no data for `slow_client_idle_seconds` is cancelled, in every
//! answer with data and over both protocols; one that waits for the data store never is.

#![cfg(test)]

mod common;

use std::time::Duration;

use accipiter_core::interfaces::{AuditEvent, CancelledBy, Status};
use axum::http::StatusCode;
use common::memory::{Door, paused};
use common::*;
use hyper::body::Incoming;
use hyper::client::conn::http2::SendRequest;
use hyper_util::rt::{TokioExecutor, TokioIo};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::time::timeout;

/// The rows of a batch of 1 MiB.
const ROWS: usize = 131_072;

/// More than the held margin of the door, and little enough that the execution ends.
const LARGE: Behavior = Behavior::Many {
    count: 12,
    rows: ROWS,
};

const SLOW: &str = "ACC_LIM_SLOW_CLIENT";

/// A question for a result in `format`.
fn question(format: &str) -> String {
    format!(
        r#"{{"contract": "accipiter.request", "contract_version": "1.0.0",
            "query": {{"metrics": ["sales.n"]}}, "result_format": "{format}"}}"#
    )
}

/// A connection that asked, over HTTP/1.1, for a result in `format`.
async fn asked(door: &Door, format: &str) -> DuplexStream {
    let body = question(format);
    let head = format!(
        "POST /v1/query HTTP/1.1\r\nhost: accipiter.test.example\r\n\
         authorization: {}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n",
        bearer(QUERY_TOKEN),
        body.len()
    );
    let mut stream = door.connect();
    stream.write_all(head.as_bytes()).await.unwrap();
    stream.write_all(body.as_bytes()).await.unwrap();
    stream
}

/// The code and the author of the end of the one request of `door`, once it ended.
fn end(door: &Door) -> Option<(Option<String>, Option<CancelledBy>)> {
    door.data.audit.events().iter().find_map(|event| {
        let AuditEvent::RequestEnd(end) = event else {
            return None;
        };
        let (code, by) = match &end.status {
            Status::Cancelled { code, by } => (Some(code.to_string()), Some(*by)),
            Status::Error { code } => (Some(code.to_string()), None),
            Status::Ok => (None, None),
        };
        Some((code, by))
    })
}

/// Whether the connection `stream` was closed; what it still held is read first.
async fn is_closed(stream: &mut DuplexStream) -> bool {
    let mut rest = Vec::new();
    let read = stream.read_to_end(&mut rest);
    timeout(Duration::from_millis(10), read).await.is_ok()
}

// Covers: behavior/limits/lanes-and-fairness.md#13
#[test]
fn lim_7_3_a_client_that_stops_reading_is_cancelled_after_sixty_seconds() {
    paused().block_on(async {
        let door = Door::open(Mode::Upstream(None)).await;
        door.data.set(LARGE);
        let mut stream = asked(&door, "arrow").await;
        door.pass(Duration::from_secs(58)).await;
        assert_eq!(end(&door), None, "cancelled early");
        door.pass(Duration::from_secs(4)).await;
        assert_eq!(
            end(&door),
            Some((Some(SLOW.to_owned()), Some(CancelledBy::Limit)))
        );
        assert!(is_closed(&mut stream).await);
    });
}

#[test]
fn lim_7_3_the_time_restarts_with_every_byte_the_client_takes() {
    paused().block_on(async {
        let door = Door::open(Mode::Upstream(None)).await;
        door.data.set(LARGE);
        let mut stream = asked(&door, "arrow").await;
        for _ in 0..4 {
            door.pass(Duration::from_secs(50)).await;
            stream.read_u8().await.unwrap();
        }
        assert_eq!(end(&door), None, "a client that reads was cancelled");
        door.pass(Duration::from_secs(62)).await;
        assert_eq!(
            end(&door),
            Some((Some(SLOW.to_owned()), Some(CancelledBy::Limit)))
        );
    });
}

#[test]
fn lim_7_3_a_complete_answer_that_its_client_does_not_take_is_cut_too() {
    paused().block_on(async {
        let door = Door::open(Mode::Upstream(None)).await;
        door.data.set(Behavior::Many {
            count: 4,
            rows: ROWS,
        });
        for format in ["json", "arrow"] {
            let mut stream = asked(&door, format).await;
            door.pass(Duration::from_secs(62)).await;
            assert!(is_closed(&mut stream).await, "{format} is still open");
        }
    });
}

// Covers: behavior/limits/lanes-and-fairness.md#28
#[test]
fn lim_7_3_a_client_that_waits_for_the_data_store_is_not_slow() {
    runtime().block_on(async {
        let door = Door::open(Mode::Upstream(None)).await;
        door.data.set(Behavior::ManyUntilCancelled {
            count: 12,
            rows: ROWS,
        });
        let mut stream = asked(&door, "arrow").await;
        // It takes the 12 MiB there are; then the data store says nothing for 70 seconds.
        let mut taken = vec![0_u8; 12 << 20];
        stream.read_exact(&mut taken).await.unwrap();
        let mut rest = vec![0_u8; 1 << 16];
        let quiet = Duration::from_millis(300);
        while timeout(quiet, stream.read(&mut rest)).await.is_ok() {}
        door.clock.advance(Duration::from_secs(70));
        tokio::time::sleep(Duration::from_millis(2500)).await;
        assert_eq!(end(&door), None);
        assert!(timeout(quiet, stream.read(&mut rest)).await.is_err());
    });
}

/// An HTTP/2 connection to `door`, whose requests share it.
async fn http2(door: &Door) -> SendRequest<String> {
    let stream = TokioIo::new(door.connect());
    let mut client = hyper::client::conn::http2::Builder::new(TokioExecutor::new());
    let client = client.initial_connection_window_size(16 << 20);
    let (sender, connection) = client.handshake(stream).await.unwrap();
    tokio::spawn(connection);
    sender
}

/// The answer to `method` `path` with `body` over `sender`.
async fn send(
    sender: &mut SendRequest<String>,
    method: &str,
    path: &str,
    body: &str,
) -> hyper::Response<Incoming> {
    let authorization = bearer(QUERY_TOKEN);
    let headers = [
        ("authorization", authorization.as_str()),
        ("content-type", "application/json"),
    ];
    let target = format!("http://accipiter.test.example{path}");
    let headers = if body.is_empty() { &[][..] } else { &headers };
    let sent = sender.send_request(request(method, &target, headers, body));
    sent.await.unwrap()
}

#[test]
fn lim_7_3_over_http_2_only_the_answer_that_is_not_taken_is_cancelled() {
    paused().block_on(async {
        let door = Door::open(Mode::Upstream(None)).await;
        door.data.set(LARGE);
        let mut sender = http2(&door).await;
        let unread = send(&mut sender, "POST", "/v1/query", &question("arrow")).await;
        assert_eq!(unread.status(), StatusCode::OK);
        for _ in 0..58 {
            door.pass(Duration::from_secs(1)).await;
            let health = send(&mut sender, "GET", "/healthz", "").await;
            assert_eq!(health.status(), StatusCode::OK);
        }
        assert_eq!(end(&door), None, "cancelled early");
        door.pass(Duration::from_secs(4)).await;
        assert_eq!(
            end(&door),
            Some((Some(SLOW.to_owned()), Some(CancelledBy::Limit)))
        );
        assert!(sender.is_closed(), "no answer of it is taken");
    });
}

#[test]
fn lim_7_3_a_client_that_reads_everything_gets_the_whole_answer() {
    paused().block_on(async {
        let door = Door::open(Mode::Upstream(None)).await;
        door.data.set(LARGE);
        let mut sender = http2(&door).await;
        let answer = send(&mut sender, "POST", "/v1/query", &question("arrow")).await;
        let body = axum::body::to_bytes(axum::body::Body::new(answer.into_body()), usize::MAX);
        assert!(body.await.unwrap().len() > 12 << 20);
        assert_eq!(end(&door), Some((None, None)));
    });
}
