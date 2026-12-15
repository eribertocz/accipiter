//! The time limits of a connection, on an in-process door whose runtime clock is paused:
//! `spec/doors/api/transport.md` cases 15 to 17 and 20 to 22 (API-2.12). Cases 18 and 19 are
//! unit tests of the accept loop.
//!
//! The door serves in-memory connections: a paused clock advances only when every task waits,
//! and with no byte in flight outside the runtime, a task that waits has nothing left to read.

#![cfg(test)]

mod common;

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use accipiter_core::QueryPath;
use accipiter_door_api::{DoorSwitch, Listener, start};
use axum::http::StatusCode;
use common::*;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, DuplexStream, duplex};
use tokio::sync::{Mutex, mpsc};
use tokio::time::{sleep, timeout};

/// A current-thread runtime with I/O and a paused clock, which advances whenever every task
/// waits.
fn paused() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .build()
        .unwrap()
}

/// The in-memory connections a test opens to its door.
struct Connections(Mutex<mpsc::UnboundedReceiver<DuplexStream>>);

impl Listener for Connections {
    type Stream = DuplexStream;

    async fn accept(&self) -> io::Result<(DuplexStream, SocketAddr)> {
        match self.0.lock().await.recv().await {
            Some(stream) => Ok((stream, "192.0.2.7:40000".parse().unwrap())),
            None => std::future::pending().await,
        }
    }
}

/// A door that serves in-memory connections, in the current runtime.
struct Door {
    connections: mpsc::UnboundedSender<DuplexStream>,
    events: Arc<Recorded>,
}

impl Door {
    /// Starts a door in `mode`.
    async fn open(mode: Mode) -> Self {
        let (path, clock, events) = request_path_with(None);
        let (components, _) = Data::new(clock);
        let path = Arc::new(QueryPath::new(path, components));
        let switch = DoorSwitch::On(settings(mode, "127.0.0.1:0".parse().unwrap()));
        let door = start(switch, path).await.unwrap().unwrap();
        let (connections, accepted) = mpsc::unbounded_channel();
        tokio::spawn(door.serve_from(Connections(Mutex::new(accepted))));
        Self {
            connections,
            events,
        }
    }

    /// A new connection, as its client sees it.
    fn connect(&self) -> DuplexStream {
        let (client, server) = duplex(64 * 1024);
        self.connections.send(server).unwrap();
        client
    }
}

/// What `stream` receives until it is closed, if it is closed within `within`.
async fn closed_within<S: AsyncRead + Unpin>(stream: &mut S, within: Duration) -> Option<Vec<u8>> {
    timeout(within, async {
        let mut received = Vec::new();
        let mut buffer = [0_u8; 1024];
        loop {
            match stream.read(&mut buffer).await {
                Ok(0) | Err(_) => return received,
                Ok(read) => received.extend_from_slice(&buffer[..read]),
            }
        }
    })
    .await
    .ok()
}

/// Asserts that `stream` stays open and silent for `open`, then is closed without a response,
/// within the resolution of the timers of the runtime.
async fn closed_after<S: AsyncRead + Unpin>(stream: &mut S, open: Duration) {
    let early = Duration::from_millis(5);
    assert_eq!(
        closed_within(stream, open.checked_sub(early).unwrap()).await,
        None,
        "closed early"
    );
    let received = closed_within(stream, early * 2).await.expect("still open");
    assert!(received.is_empty(), "a response was sent");
}

const HEADERS_LIMIT: Duration = Duration::from_secs(10);
const BODY_LIMIT: Duration = Duration::from_secs(30);
const IDLE_LIMIT: Duration = Duration::from_secs(60);

#[test]
fn api_2_12_a_connection_that_sends_nothing_is_closed_after_ten_seconds() {
    paused().block_on(async {
        for mode in [Mode::Upstream(None), Mode::Direct] {
            let door = Door::open(mode).await;
            let mut stream = door.connect();
            closed_after(&mut stream, HEADERS_LIMIT).await;
        }
    });
}

#[test]
fn api_2_12_headers_sent_one_byte_at_a_time_are_cut_ten_seconds_after_the_start() {
    paused().block_on(async {
        let door = Door::open(Mode::Upstream(None)).await;
        let stream = door.connect();
        let (mut reading, mut writing) = tokio::io::split(stream);
        let trickle = tokio::spawn(async move {
            for byte in b"GET /healthz HTTP/1.1\r\nhost: accipiter.test.example\r\n" {
                sleep(Duration::from_millis(700)).await;
                if writing.write_all(&[*byte]).await.is_err() {
                    return;
                }
            }
        });
        closed_after(&mut reading, HEADERS_LIMIT).await;
        trickle.abort();
        assert_eq!(door.events.records(), []);
    });
}

#[test]
fn api_2_12_an_incomplete_body_is_cut_thirty_seconds_after_the_headers_and_not_processed() {
    paused().block_on(async {
        let door = Door::open(Mode::Upstream(None)).await;
        let mut stream = door.connect();
        sleep(Duration::from_secs(4)).await;
        stream
            .write_all(
                b"POST /v1/query HTTP/1.1\r\nhost: accipiter.test.example\r\n\
                  content-type: application/json\r\ncontent-length: 1000\r\n\r\n{\"model\":",
            )
            .await
            .unwrap();
        closed_after(&mut stream, BODY_LIMIT).await;
        assert_eq!(door.events.records(), [], "the request was processed");
    });
}

/// Asks `/healthz` on `stream` over HTTP/1.1 and reads its answer, which has no body.
async fn health_answered(stream: &mut DuplexStream) -> bool {
    let asked = stream
        .write_all(b"GET /healthz HTTP/1.1\r\nhost: accipiter.test.example\r\n\r\n")
        .await;
    let mut answer = Vec::new();
    while asked.is_ok() && !answer.ends_with(b"\r\n\r\n") {
        match stream.read_u8().await {
            Ok(byte) => answer.push(byte),
            Err(_) => return false,
        }
    }
    let answer = String::from_utf8(answer).unwrap();
    answer.starts_with("HTTP/1.1 200") && answer.contains("\r\ncontent-length: 0\r\n")
}

#[test]
fn api_2_12_a_request_59_seconds_after_a_response_is_answered() {
    paused().block_on(async {
        let door = Door::open(Mode::Upstream(None)).await;
        let mut stream = door.connect();
        assert!(health_answered(&mut stream).await);
        sleep(IDLE_LIMIT.checked_sub(Duration::from_secs(1)).unwrap()).await;
        assert!(health_answered(&mut stream).await);
    });
}

#[test]
fn api_2_12_a_connection_silent_60_seconds_after_a_response_is_closed() {
    paused().block_on(async {
        let door = Door::open(Mode::Upstream(None)).await;
        let mut stream = door.connect();
        assert!(health_answered(&mut stream).await);
        closed_after(&mut stream, IDLE_LIMIT).await;
    });
}

#[test]
fn api_2_12_headers_trickled_after_a_response_are_cut_60_seconds_after_it() {
    paused().block_on(async {
        let door = Door::open(Mode::Upstream(None)).await;
        let mut stream = door.connect();
        assert!(health_answered(&mut stream).await);
        let (mut reading, mut writing) = tokio::io::split(stream);
        let trickle = tokio::spawn(async move {
            for byte in b"GET /v1/query HTTP/1.1\r\nhost: accipiter.test.example\r\nx-padding: \
                          aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\r\n"
            {
                sleep(Duration::from_millis(700)).await;
                if writing.write_all(&[*byte]).await.is_err() {
                    return;
                }
            }
        });
        closed_after(&mut reading, IDLE_LIMIT).await;
        trickle.abort();
        assert_eq!(door.events.records(), []);
    });
}

#[test]
fn api_2_12_an_http_2_connection_without_a_request_is_closed_sixty_seconds_after_a_response() {
    paused().block_on(async {
        let door = Door::open(Mode::Upstream(None)).await;
        let stream = door.connect();
        let (mut sender, connection) = hyper::client::conn::http2::handshake(
            hyper_util::rt::TokioExecutor::new(),
            hyper_util::rt::TokioIo::new(stream),
        )
        .await
        .unwrap();
        let mut connection = tokio::spawn(connection);
        let response = sender
            .send_request(request(
                "GET",
                "http://accipiter.test.example/healthz",
                &[],
                "",
            ))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        drop(response);
        let early = Duration::from_millis(5);
        assert!(
            timeout(IDLE_LIMIT.checked_sub(early).unwrap(), &mut connection)
                .await
                .is_err()
        );
        assert!(timeout(early * 2, &mut connection).await.is_ok());
    });
}
