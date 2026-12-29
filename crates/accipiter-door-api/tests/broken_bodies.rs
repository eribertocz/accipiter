//! A body that cannot be read and a body over the size limit, on every path of the door:
//! `spec/doors/api/transport.md` cases 25 to 27 (API-2.8, API-2.12).
//!
//! The door serves in-memory connections in a runtime whose clock is paused: a wait of the door
//! would take none of the real time, so the tests look at the clock of the runtime.

#![cfg(test)]

mod common;

use std::time::Duration;

use accipiter_door_api::routes::ROUTES;
use accipiter_http::body::MAXIMUM_BODY;
use common::memory::{Door, paused};
use common::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::time::{Instant, timeout};

/// The headers of a request of `method` to `path`, with `token` if there is one, and those of
/// `framing`, which say how its body ends.
fn head(method: &str, path: &str, token: Option<&str>, framing: &str) -> String {
    let token = token.map_or_else(String::new, |token| {
        format!("authorization: {}\r\n", bearer(token))
    });
    format!(
        "{method} {path} HTTP/1.1\r\nhost: accipiter.test.example\r\n\
         content-type: application/json\r\n{token}{framing}\r\n\r\n"
    )
}

// Covers: doors/api/transport.md#25
#[test]
fn api_2_12_a_body_that_cannot_be_read_closes_the_connection_without_a_response() {
    paused().block_on(async {
        let door = Door::open(Mode::Upstream(None)).await;
        // A length and no byte of it before the client ends its side, and a chunk whose size is
        // not a number.
        let broken = [
            ("content-length: 9", ""),
            ("content-length: 9", "{"),
            ("transfer-encoding: chunked", "z\r\n{}\r\n0\r\n\r\n"),
        ];
        for path in ["/v1/query", "/v1/capabilities", "/healthz", "/none"] {
            for token in [None, Some(ALL_TOKEN)] {
                for (framing, sent) in broken {
                    let mut client = door.connect();
                    let started = Instant::now();
                    let head = head("POST", path, token, framing);
                    client.write_all(head.as_bytes()).await.unwrap();
                    client.write_all(sent.as_bytes()).await.unwrap();
                    if framing.starts_with("content-length") {
                        client.shutdown().await.unwrap();
                    }
                    let mut received = Vec::new();
                    // The door may drop the connection before it reads all that was sent.
                    let _ = client.read_to_end(&mut received).await;
                    assert_eq!(String::from_utf8_lossy(&received), "", "{path} {framing}");
                    assert!(started.elapsed() < Duration::from_secs(1), "{path}: late");
                }
            }
        }
        assert_eq!(door.events.records(), [], "a request was processed");
        assert!(door.data.audit.events().is_empty(), "one was recorded");
    });
}

/// The answer to a request of `method` to `path` with a body one byte over the size limit.
async fn oversized(door: &Door, method: &str, path: &str, token: Option<&str>) -> String {
    let (mut reading, mut writing) = tokio::io::split(door.connect());
    let framing = format!("content-length: {}", MAXIMUM_BODY + 1);
    let request = head(method, path, token, &framing);
    let send = async {
        writing.write_all(request.as_bytes()).await.unwrap();
        // It fails when the door has already answered and closed.
        let _ = writing.write_all(&vec![b' '; MAXIMUM_BODY + 1]).await;
    };
    let mut answer = Vec::new();
    let ((), read) = tokio::join!(send, reading.read_to_end(&mut answer));
    read.unwrap();
    String::from_utf8(answer).unwrap()
}

// Covers: doors/api/transport.md#26
#[test]
fn api_2_8_a_body_over_the_limit_is_refused_on_every_path_after_the_token() {
    paused().block_on(async {
        let door = Door::open(Mode::Upstream(None)).await;
        let catalog = oversized(&door, "GET", "/v1/catalog", Some(ALL_TOKEN)).await;
        assert!(catalog.starts_with("HTTP/1.1 413 "), "{catalog}");
        assert!(catalog.contains("ACC_REC_REQUEST_TOO_LARGE"), "{catalog}");
        let unknown = oversized(&door, "GET", "/v1/catalog", None).await;
        assert!(unknown.starts_with("HTTP/1.1 401 "), "{unknown}");
        for path in ["/healthz", "/readyz"] {
            let health = oversized(&door, "GET", path, None).await;
            assert!(health.starts_with("HTTP/1.1 413 "), "{health}");
            assert!(health.ends_with("\r\n\r\n"), "a body: {health}");
        }
    });
}

#[test]
fn api_2_8_no_function_answers_an_internal_error_to_a_body_over_the_limit() {
    paused().block_on(async {
        let door = Door::open(Mode::Upstream(None)).await;
        for route in ROUTES {
            let path = route.path().as_str().replace(['{', '}'], "");
            if path == "/v1/admin/models" && route.method().http_name() == "POST" {
                continue; // Its limit is larger: ADM-3.1.
            }
            let method = route.method().http_name();
            let answer = oversized(&door, method, &path, Some(ALL_TOKEN)).await;
            let refused = answer.starts_with("HTTP/1.1 413 ");
            assert!(refused, "{method} {path}: {answer}");
        }
    });
}

/// A frame of HTTP/2.
fn frame(kind: u8, flags: u8, stream: u32, payload: &[u8]) -> Vec<u8> {
    let length = u32::try_from(payload.len()).unwrap().to_be_bytes();
    let mut frame = length[1..].to_vec();
    frame.extend([kind, flags]);
    frame.extend(stream.to_be_bytes());
    frame.extend(payload);
    frame
}

const DATA: u8 = 0;
const HEADERS: u8 = 1;
const RESET: u8 = 3;
const SETTINGS: u8 = 4;
const GO_AWAY: u8 = 7;
const END_STREAM: u8 = 1;
const END_HEADERS: u8 = 4;

/// The headers of a request with a body on `stream`, each one a literal of HPACK.
fn asked(stream: u32) -> Vec<u8> {
    let token = bearer(ALL_TOKEN);
    let headers = [
        (":method", "POST"),
        (":scheme", "http"),
        (":path", "/v1/catalog/search"),
        (":authority", "accipiter.test.example"),
        ("content-type", "application/json"),
        ("authorization", token.as_str()),
    ];
    let mut block = Vec::new();
    for (name, value) in headers {
        block.push(0);
        for text in [name, value] {
            block.push(u8::try_from(text.len()).unwrap());
            block.extend(text.as_bytes());
        }
    }
    frame(HEADERS, END_HEADERS, stream, &block)
}

/// The kind and the stream of the next frame `client` receives.
async fn received(client: &mut DuplexStream) -> (u8, u32) {
    let mut head = [0; 9];
    client.read_exact(&mut head).await.expect("a frame");
    let length = u32::from_be_bytes([0, head[0], head[1], head[2]]);
    let mut payload = vec![0; usize::try_from(length).unwrap()];
    client.read_exact(&mut payload).await.unwrap();
    let stream = u32::from_be_bytes([head[5], head[6], head[7], head[8]]);
    (head[3], stream)
}

// Covers: doors/api/transport.md#27
#[test]
fn api_2_12_over_http_2_a_cancelled_stream_leaves_the_others() {
    const NO_ERROR: u32 = 0;
    const CANCEL: u32 = 8;
    paused().block_on(async {
        for code in [NO_ERROR, CANCEL] {
            let door = Door::open(Mode::Upstream(None)).await;
            let mut client = door.connect();
            let whole = br#"{"text":"orders"}"#;
            let mut sent = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n".to_vec();
            sent.extend(frame(SETTINGS, 0, 0, &[]));
            sent.extend(asked(1));
            sent.extend(asked(3));
            sent.extend(frame(DATA, 0, 1, whole));
            sent.extend(frame(DATA, 0, 3, &whole[..5]));
            client.write_all(&sent).await.unwrap();
            // The door reads the two bodies before one of them breaks off.
            tokio::time::sleep(Duration::from_millis(10)).await;
            let mut sent = frame(RESET, 0, 1, &code.to_be_bytes());
            sent.extend(frame(DATA, END_STREAM, 3, &whole[5..]));
            client.write_all(&sent).await.unwrap();
            let answered = async {
                loop {
                    match received(&mut client).await {
                        (HEADERS, stream) => return stream,
                        (kind, _) => assert_ne!(kind, GO_AWAY, "the connection ends"),
                    }
                }
            };
            let answered = timeout(Duration::from_secs(5), answered).await;
            assert_eq!(answered, Ok(3), "{code}");
            // Only the whole request was processed.
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert_eq!(door.data.audit.events().len(), 1, "{code}");
        }
    });
}
