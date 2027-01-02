//! The answer to a body over its size limit reaches its client, which may still be sending the
//! body (`spec/behavior/admin/models.md` case 16, ADM-3.1a, REC-2.5): over HTTP/1.1 the door
//! ends its side of the connection and discards what arrives, within a limit of time and of
//! bytes; over HTTP/2 only the stream ends.

#![cfg(test)]

mod common;

use std::io::{Read, Write};
use std::net::TcpStream as Socket;
use std::pin::{Pin, pin};
use std::sync::{Arc, mpsc};
use std::task::{Context, Poll};
use std::time::Duration;

use accipiter_core::{Clock as _, QueryPath, SystemClock};
use accipiter_door_api::{DoorSwitch, start};
use axum::body::{Body, Bytes, HttpBody};
use axum::http::{Request, StatusCode};
use common::memory::{Door, paused};
use common::*;
use hyper::body::Frame;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream};
use tokio::net::TcpStream;
use tokio::sync::oneshot;
use tokio::time::{sleep, timeout};

/// One mebibyte.
const MIB: usize = 1024 * 1024;

/// The size of the registrations written whole: what is left of them after the door answers does
/// not fit in the buffers of the system, so a client can only write it if the door reads it.
const WHOLE_BODY: usize = 30 * MIB;

/// How many times a test repeats an exchange whose failure depends on timing.
const REPETITIONS: usize = 20;

/// How long a connection stays open after an early answer, at most.
const LINGER_LIMIT: Duration = Duration::from_secs(5);

/// The headers of a registration of `length` bytes.
fn registration_headers(length: usize) -> String {
    format!(
        "POST /v1/admin/models HTTP/1.1\r\nhost: accipiter.test.example\r\n\
         authorization: {}\r\ncontent-type: application/json\r\ncontent-length: {length}\r\n\r\n",
        bearer(ADMIN_TOKEN)
    )
}

/// Asserts that `answer` is status 413 with the code.
fn assert_too_large(answer: &[u8]) {
    let answer = String::from_utf8_lossy(answer);
    assert!(answer.starts_with("HTTP/1.1 413 "), "{answer}");
    assert!(answer.contains("ACC_REC_REQUEST_TOO_LARGE"), "{answer}");
}

/// Writes a registration of [`WHOLE_BODY`] bytes whole, in pieces of `piece` bytes with `pause` between them,
/// and only then reads the answer until the door ends its side.
async fn write_whole_then_read<S>(mut stream: S, piece: usize, pause: Duration) -> Vec<u8>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let headers = registration_headers(WHOLE_BODY);
    stream.write_all(headers.as_bytes()).await.unwrap();
    let bytes = vec![b'm'; piece];
    for _ in 0..(WHOLE_BODY / piece) {
        stream.write_all(&bytes).await.expect("the body is taken");
        if !pause.is_zero() {
            stream.flush().await.unwrap();
            sleep(pause).await;
        }
    }
    stream.flush().await.unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await.expect("the answer");
    answer
}

#[test]
fn adm_3_1a_a_client_that_writes_the_whole_body_first_receives_the_refusal() {
    let door = Harness::start(Mode::Upstream(None));
    for _ in 0..REPETITIONS {
        let answer = runtime().block_on(async {
            let stream = TcpStream::connect(door.address).await.unwrap();
            write_whole_then_read(stream, MIB, Duration::ZERO).await
        });
        assert_too_large(&answer);
    }
}

#[test]
fn adm_3_1a_a_client_that_writes_the_body_slowly_receives_the_refusal() {
    let door = Harness::start(Mode::Upstream(None));
    for _ in 0..3 {
        let answer = runtime().block_on(async {
            let stream = TcpStream::connect(door.address).await.unwrap();
            write_whole_then_read(stream, 64 * 1024, Duration::from_millis(1)).await
        });
        assert_too_large(&answer);
    }
}

#[test]
fn adm_3_1a_a_client_that_writes_the_whole_body_first_receives_the_refusal_over_tls() {
    let door = Harness::start(Mode::Direct);
    for _ in 0..REPETITIONS {
        let answer = runtime().block_on(async {
            let stream = TcpStream::connect(door.address).await.unwrap();
            let stream = connect_tls(stream, &[&rustls::version::TLS13], &[b"http/1.1"])
                .await
                .unwrap();
            write_whole_then_read(stream, MIB, Duration::ZERO).await
        });
        assert_too_large(&answer);
    }
}

/// The size of the part of a refused body that its client sends first: past the 21 MiB of the limit
/// of a registration, so that the door answers and starts to discard.
const REFUSED_PART: usize = 22 * MIB;

/// While the door discards what the clients of several refused bodies still send, it accepts and
/// answers every other connection, over TLS too.
#[test]
fn adm_3_1a_discarding_refused_bodies_does_not_delay_another_connection() {
    let door = Harness::start(Mode::Direct);
    let (sending, still_sending) = tokio::sync::watch::channel(true);
    let address = door.address;
    let (refused, ready) = mpsc::channel();
    let clients: Vec<_> = (0..4)
        .map(|_| {
            let (refused, still_sending) = (refused.clone(), still_sending.clone());
            std::thread::spawn(move || {
                runtime().block_on(async {
                    let stream = TcpStream::connect(address).await.unwrap();
                    let protocols: &[&[u8]] = &[b"http/1.1"];
                    let versions = [&rustls::version::TLS13];
                    let stream = connect_tls(stream, &versions, protocols).await.unwrap();
                    let (mut reading, mut writing) = tokio::io::split(stream);
                    let headers = registration_headers(1024 * MIB);
                    writing.write_all(headers.as_bytes()).await.unwrap();
                    writing.write_all(&vec![b'm'; REFUSED_PART]).await.unwrap();
                    let mut answer = [0; 13];
                    reading.read_exact(&mut answer).await.unwrap();
                    assert_eq!(&answer, b"HTTP/1.1 413 ");
                    refused.send(()).unwrap();
                    let mut discarded = 0;
                    // A write fails once the door reaches the limit of time.
                    while *still_sending.borrow()
                        && writing.write_all(b"m").await.is_ok()
                        && writing.flush().await.is_ok()
                    {
                        discarded += 1;
                        sleep(Duration::from_millis(2)).await;
                    }
                    discarded
                })
            })
        })
        .collect();
    for _ in 0..clients.len() {
        ready.recv().unwrap();
    }
    let clock = SystemClock::new();
    let started = clock.now_monotonic();
    for _ in 0..REPETITIONS {
        let answer = door.get("/healthz", &[]);
        assert_eq!(answer.status, StatusCode::OK);
    }
    let taken = clock.now_monotonic().duration_since(started);
    sending.send(false).unwrap();
    for client in clients {
        assert!(client.join().unwrap() > 0, "nothing was discarded");
    }
    assert!(taken < LINGER_LIMIT, "{taken:?}");
}

/// A body of `remaining` chunks of 64 KiB.
struct Chunks {
    remaining: usize,
}

impl HttpBody for Chunks {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        if self.remaining == 0 {
            return Poll::Ready(None);
        }
        self.remaining -= 1;
        Poll::Ready(Some(Ok(Frame::data(Bytes::from(vec![b'm'; 64 * 1024])))))
    }
}

#[test]
fn adm_3_1a_over_http_2_only_the_stream_of_the_refusal_ends() {
    let door = Harness::start(Mode::Direct);
    let authorization = bearer(ADMIN_TOKEN);
    let register = |chunks| {
        Request::builder()
            .method("POST")
            .uri("https://accipiter.test.example/v1/admin/models")
            .header("authorization", &authorization)
            .header("content-type", "application/json")
            .body(Body::new(Chunks { remaining: chunks }))
            .unwrap()
    };
    runtime().block_on(async {
        let stream = TcpStream::connect(door.address).await.unwrap();
        let stream = connect_tls(stream, &[&rustls::version::TLS13], &[b"h2"])
            .await
            .unwrap();
        let (mut sender, connection) = hyper::client::conn::http2::handshake(
            hyper_util::rt::TokioExecutor::new(),
            hyper_util::rt::TokioIo::new(stream),
        )
        .await
        .unwrap();
        tokio::spawn(connection);
        for _ in 0..REPETITIONS {
            let response = sender.send_request(register(22 * 16)).await.unwrap();
            assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
            let body = axum::body::to_bytes(Body::new(response.into_body()), MIB)
                .await
                .unwrap();
            let problem: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(problem["code"], "ACC_REC_REQUEST_TOO_LARGE");
        }
    });
}

/// A connection to `door` that sent the headers of a registration of a gibibyte.
async fn registering(door: &Door) -> DuplexStream {
    let mut client = door.connect();
    let headers = registration_headers(1024 * MIB);
    client.write_all(headers.as_bytes()).await.unwrap();
    client
}

/// Reads the refusal from `reading` until the door ends its side.
async fn read_refusal(mut reading: impl AsyncRead + Unpin) {
    let mut answer = Vec::new();
    reading.read_to_end(&mut answer).await.unwrap();
    assert_too_large(&answer);
}

#[test]
fn adm_3_1a_a_client_that_never_stops_sending_is_closed_at_the_limit_of_bytes() {
    paused().block_on(async {
        let door = Door::open(Mode::Upstream(None)).await;
        let client = registering(&door).await;
        let (reading, mut writing) = tokio::io::split(client);
        let refused = tokio::spawn(read_refusal(reading));
        let piece = vec![b'm'; 64 * 1024];
        let mut sent = 0;
        while writing.write_all(&piece).await.is_ok() {
            sent += piece.len();
            assert!(sent < 64 * MIB, "the door never closes");
        }
        refused.await.unwrap();
        // The 21 MiB of the limit of a registration, then the 16 MiB discarded.
        assert!((37 * MIB..38 * MIB).contains(&sent), "{sent} bytes");
    });
}

#[test]
fn adm_3_1a_a_client_that_sends_slowly_for_ever_is_closed_at_the_limit_of_time() {
    paused().block_on(async {
        let door = Door::open(Mode::Upstream(None)).await;
        let mut client = registering(&door).await;
        let piece = vec![b'm'; MIB];
        for _ in 0..21 {
            client.write_all(&piece).await.unwrap();
        }
        client.write_all(b"m").await.unwrap();
        let (reading, mut writing) = tokio::io::split(client);
        read_refusal(reading).await;
        let mut sending = pin!(async {
            while writing.write_all(b"m").await.is_ok() {
                sleep(Duration::from_millis(10)).await;
            }
        });
        let early = Duration::from_millis(20);
        let before = LINGER_LIMIT.checked_sub(early).unwrap();
        assert!(timeout(before, sending.as_mut()).await.is_err(), "early");
        assert!(timeout(early * 3, sending).await.is_ok(), "still open");
    });
}

#[test]
fn adm_10_3_a_client_that_still_sends_its_refused_body_does_not_delay_the_stop() {
    let (address, listening) = mpsc::channel();
    let (stop, stopped) = oneshot::channel::<()>();
    let (ended, end) = mpsc::channel();
    std::thread::spawn(move || {
        runtime().block_on(async move {
            let (path, clock, _) = request_path_with(None);
            let (components, _) = Data::new(clock);
            let path = Arc::new(QueryPath::new(path, components));
            let listen = "127.0.0.1:0".parse().unwrap();
            let switch = DoorSwitch::On(Box::new(settings(Mode::Upstream(None), listen)));
            let door = start(switch, path).await.unwrap().unwrap();
            address.send(door.local_address().unwrap()).unwrap();
            let stop = async {
                let _ = stopped.await;
            };
            door.serve_until(stop, Duration::from_secs(60)).await;
            ended.send(()).unwrap();
        });
    });
    let mut client = Socket::connect(listening.recv().unwrap()).unwrap();
    let headers = registration_headers(1024 * MIB);
    client.write_all(headers.as_bytes()).unwrap();
    client.write_all(&vec![b'm'; 21 * MIB + 1]).unwrap();
    let mut answer = Vec::new();
    client.read_to_end(&mut answer).unwrap();
    assert_too_large(&answer);
    stop.send(()).unwrap();
    end.recv_timeout(LINGER_LIMIT / 2)
        .expect("the door stops at once");
}
