//! The HTTP/1.1 exchanges of the isolation tests with the API door of the replica.

use std::fmt::Write as _;
use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use serde_json::Value;

/// One answer: the status code, the header lines, lower-cased, and the body, unchunked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub headers: String,
    pub body: Vec<u8>,
}

impl Answer {
    /// The body as JSON.
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|_| panic!("{} is not JSON: {}", self.status, self.text()))
    }

    /// The value of the header `name`, in lower case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .lines()
            .find_map(|line| line.strip_prefix(&format!("{name}: ")))
    }

    /// The body as text.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// One request to the door.
pub struct Call<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub token: Option<&'a str>,
    pub ticket: Option<&'a str>,
    pub languages: Option<&'a str>,
    pub body: Option<&'a str>,
    /// Other headers.
    pub others: &'a [(&'a str, &'a str)],
}

impl<'a> Call<'a> {
    /// `method path` with the bearer `token`, without a ticket or a body.
    pub const fn new(method: &'a str, path: &'a str, token: Option<&'a str>) -> Self {
        Self {
            method,
            path,
            token,
            ticket: None,
            languages: None,
            body: None,
            others: &[],
        }
    }

    /// The call with the JSON `body`.
    pub const fn with_body(self, body: &'a str) -> Self {
        Self {
            body: Some(body),
            ..self
        }
    }

    /// The call with the ticket `ticket` in `Accipiter-Session`.
    pub const fn with_ticket(self, ticket: &'a str) -> Self {
        Self {
            ticket: Some(ticket),
            ..self
        }
    }

    /// The call with `languages` in `Accept-Language`.
    pub const fn with_languages(self, languages: &'a str) -> Self {
        Self {
            languages: Some(languages),
            ..self
        }
    }

    fn text(&self) -> String {
        let mut head = format!(
            "{} {} HTTP/1.1\r\nHost: a.test.example\r\n",
            self.method, self.path
        );
        if let Some(token) = self.token {
            let _ = write!(head, "Authorization: Bearer {token}\r\n");
        }
        if let Some(ticket) = self.ticket {
            let _ = write!(head, "Accipiter-Session: {ticket}\r\n");
        }
        if let Some(languages) = self.languages {
            let _ = write!(head, "Accept-Language: {languages}\r\n");
        }
        for (name, value) in self.others {
            let _ = write!(head, "{name}: {value}\r\n");
        }
        let body = self.body.unwrap_or("");
        if self.body.is_some() {
            let _ = write!(
                head,
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                body.len()
            );
        }
        format!("{head}Connection: close\r\n\r\n{body}")
    }
}

/// The body of a chunked answer, unchunked (RFC 9112, section 7.1).
fn unchunked(mut body: &[u8]) -> Vec<u8> {
    let mut whole = Vec::new();
    loop {
        let line = body.windows(2).position(|pair| pair == b"\r\n").unwrap();
        let size = std::str::from_utf8(&body[..line]).unwrap();
        let size = usize::from_str_radix(size.split(';').next().unwrap().trim(), 16).unwrap();
        if size == 0 {
            return whole;
        }
        whole.extend_from_slice(&body[line + 2..line + 2 + size]);
        body = &body[line + 2 + size + 2..];
    }
}

/// Sends `call` to `address` and reads the whole answer.
pub fn send(address: SocketAddr, call: &Call<'_>) -> Answer {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(120)))
        .unwrap();
    stream.write_all(call.text().as_bytes()).unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .unwrap();
    let head = String::from_utf8(response[..split].to_vec()).unwrap();
    let (status, headers) = head.split_once("\r\n").unwrap_or((head.as_str(), ""));
    let headers = headers.to_lowercase();
    let body = &response[split + 4..];
    let body = if headers.contains("transfer-encoding: chunked") {
        unchunked(body)
    } else {
        body.to_vec()
    };
    Answer {
        status: status.split(' ').nth(1).unwrap().parse().unwrap(),
        headers,
        body,
    }
}
