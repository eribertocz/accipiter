//! The HTTP/1.1 exchanges of the test with a replica: tokens of the test issuer (IDN-12.7),
//! queries, kept receipts (API-4.2), receipt keys (RCP-4.3), the model registry (ADM-3) and the
//! audit log.

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use serde_json::Value;

/// The question of the test: the total amount of the orders of the conformance model, 22.
pub const QUESTION: &str = r#"{"contract": "accipiter.request", "contract_version": "1.0.0",
    "query": {"metrics": [{"metric": "total_amount", "alias": "total_amount"}]},
    "reference_time": "2026-11-15T12:00:00-04:00", "result_format": "json"}"#;

/// One answer: the status code, the headers, lower-cased, and the body.
pub struct Answer {
    /// The status code.
    pub status: u16,
    /// The header lines, lower-cased.
    pub headers: String,
    /// The body.
    pub body: Vec<u8>,
}

impl Answer {
    /// The body as JSON.
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|_| {
            panic!(
                "{} is not JSON: {}",
                self.status,
                String::from_utf8_lossy(&self.body)
            )
        })
    }

    /// The value of the header `name`.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{name}: ")))
    }

    /// The body as text, for the messages of the assertions.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// Sends `request` to `address` and reads the whole answer.
fn exchange(address: SocketAddr, request: &str) -> Option<Answer> {
    let mut stream = TcpStream::connect(address).ok()?;
    stream
        .set_read_timeout(Some(Duration::from_secs(120)))
        .ok()?;
    stream.write_all(request.as_bytes()).ok()?;
    let mut response = Vec::new();
    stream.read_to_end(&mut response).ok()?;
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")?;
    let head = String::from_utf8(response[..split].to_vec()).ok()?;
    let (status, headers) = head.split_once("\r\n").unwrap_or((head.as_str(), ""));
    Some(Answer {
        status: status.split(' ').nth(1)?.parse().ok()?,
        headers: headers.to_lowercase(),
        body: response[split + 4..].to_vec(),
    })
}

/// `method path` with the bearer `token`, if any, and the JSON `body`, if any; `None` when the
/// replica cannot be reached.
pub fn try_send(
    address: SocketAddr,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&str>,
) -> Option<Answer> {
    let authorization = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    let content = body.map_or_else(String::new, |body| {
        format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        )
    });
    exchange(
        address,
        &format!(
            "{method} {path} HTTP/1.1\r\nHost: a\r\n{authorization}{content}Connection: close\r\n\r\n{}",
            body.unwrap_or("")
        ),
    )
}

/// As [`try_send`], for a replica that is serving.
pub fn send(
    address: SocketAddr,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: Option<&str>,
) -> Answer {
    try_send(address, method, path, token, body)
        .unwrap_or_else(|| panic!("{method} {path} on {address} is answered"))
}

/// The user of the test, who asks the questions and owns their receipts.
pub const USER: &str = "analyst-1";

/// As [`token_of`], for [`USER`].
pub fn token(address: SocketAddr, scopes: &[&str]) -> String {
    token_of(address, USER, scopes)
}

/// A token of the test issuer of the replica at `address`, for `subject`, with
/// `scopes` and the role `analyst` of the model (IDN-12.7). Each replica in development mode has
/// its own issuer key (IDN-12.5): the same user takes a token of each.
pub fn token_of(address: SocketAddr, subject: &str, scopes: &[&str]) -> String {
    let body = serde_json::json!({"subject": subject, "scopes": scopes, "roles": ["analyst"]});
    let answer = send(address, "POST", "/dev/token", None, Some(&body.to_string()));
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json()["access_token"].as_str().unwrap().to_owned()
}

/// `text` as one path segment: every byte other than an unreserved character of RFC 3986 is
/// percent-encoded.
pub fn path_segment(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}
