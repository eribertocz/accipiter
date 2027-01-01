//! One request over HTTP/1.1 to a door on this machine, and its whole answer. The runner has no
//! protocol library: only the doors name one (ENG-1.6).

use std::fmt::Write as _;
use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpStream};
use std::time::Duration;

use crate::failure::Failure;

/// The longest wait for a byte of an answer.
const PATIENCE: Duration = Duration::from_secs(120);

/// A request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The method.
    pub method: &'static str,
    /// The path, with its query string.
    pub path: String,
    /// The headers, without those of the connection and of the length.
    pub headers: Vec<(&'static str, String)>,
    /// The body, in JSON.
    pub body: Option<String>,
}

/// An answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The status code.
    pub status: u16,
    /// The headers in their order, with their names in lower case.
    pub headers: Vec<(String, String)>,
    /// The body, unchunked.
    pub body: Vec<u8>,
}

impl Answer {
    /// The value of the header `name`, which is in lower case.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        let mut headers = self.headers.iter();
        headers.find_map(|(key, value)| (key == name).then_some(value.as_str()))
    }
}

/// Sends `request` to the port `port` of this machine and reads the whole answer.
///
/// # Errors
///
/// [`Failure`] when the connection fails or the answer is not HTTP.
pub fn send(port: u16, request: &Request) -> Result<Answer, Failure> {
    let failed = |error| Failure::new(format!("send {}", request.method), error);
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).map_err(failed)?;
    stream.set_read_timeout(Some(PATIENCE)).map_err(failed)?;
    stream
        .write_all(written(request).as_bytes())
        .map_err(failed)?;
    let mut answer = Vec::new();
    // A door that rejects a request before it read its body may reset the connection after its
    // answer: what arrived is the answer, and a cut one is refused below.
    let ended = stream.read_to_end(&mut answer);
    match (read(&answer), ended) {
        (Some(answer), _) => Ok(answer),
        (None, Err(error)) => Err(failed(error)),
        (None, Ok(_)) => Err(Failure::new("read the answer", "it is not whole")),
    }
}

/// `request` as HTTP/1.1 writes it.
fn written(request: &Request) -> String {
    let mut text = format!(
        "{} {} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n",
        request.method, request.path
    );
    for (name, value) in &request.headers {
        let _ = write!(text, "{name}: {value}\r\n");
    }
    if let Some(body) = &request.body {
        let length = body.len();
        let _ = write!(
            text,
            "Content-Type: application/json\r\nContent-Length: {length}\r\n"
        );
    }
    text.push_str("\r\n");
    text.push_str(request.body.as_deref().unwrap_or_default());
    text
}

/// The answer that `bytes` hold; `None` when it is cut or not HTTP.
fn read(bytes: &[u8]) -> Option<Answer> {
    let (head, body) = split(bytes, b"\r\n\r\n")?;
    let mut lines = std::str::from_utf8(head).ok()?.split("\r\n");
    let status = lines.next()?.split(' ').nth(1)?.parse().ok()?;
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    let mut answer = Answer {
        status,
        headers,
        body: Vec::new(),
    };
    answer.body = if answer.header("transfer-encoding") == Some("chunked") {
        unchunked(body)?
    } else {
        let length = answer.header("content-length");
        let length = length.map_or(Some(body.len()), |length| length.parse().ok())?;
        body.get(..length)?.to_vec()
    };
    Some(answer)
}

/// `bytes` before and after the first `separator`.
fn split<'a>(bytes: &'a [u8], separator: &[u8]) -> Option<(&'a [u8], &'a [u8])> {
    let mut windows = bytes.windows(separator.len());
    let at = windows.position(|window| window == separator)?;
    Some((bytes.get(..at)?, bytes.get(at + separator.len()..)?))
}

/// The content of the chunked `body` (RFC 9112, section 7.1); `None` when it is cut.
fn unchunked(mut body: &[u8]) -> Option<Vec<u8>> {
    let mut whole = Vec::new();
    loop {
        let (size, rest) = split(body, b"\r\n")?;
        let size = std::str::from_utf8(size).ok()?.split(';').next()?;
        let size = usize::from_str_radix(size.trim(), 16).ok()?;
        if size == 0 {
            return Some(whole);
        }
        whole.extend_from_slice(rest.get(..size)?);
        body = rest.get(size + 2..)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cfs_3_2_a_whole_answer_is_read_and_a_cut_one_is_not() {
        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nA-Name: B\r\n\r\n\
                        3\r\n{\"c\r\n6\r\n\":\"d\"}\r\n0\r\n\r\n";
        let answer = read(chunked).unwrap();
        assert_eq!((answer.status, answer.header("a-name")), (200, Some("B")));
        assert_eq!(answer.body, b"{\"c\":\"d\"}");
        assert_eq!(read(&chunked[..chunked.len() - 8]), None);
        let plain = b"HTTP/1.1 202 Accepted\r\nContent-Length: 2\r\n\r\n{}";
        assert_eq!(read(plain).unwrap().body, b"{}");
        assert_eq!(read(&plain[..plain.len() - 1]), None);
    }

    #[test]
    fn cfs_3_2_a_request_without_a_body_states_no_length() {
        let mut request = Request {
            method: "GET",
            path: "/v1/capabilities".to_owned(),
            headers: vec![("Accept", "application/json".to_owned())],
            body: None,
        };
        let text = written(&request);
        assert!(text.contains("\r\nAccept: application/json\r\n") && text.ends_with("\r\n\r\n"));
        assert!(!text.contains("Content-Length"));
        request.body = Some("{}".to_owned());
        assert!(written(&request).ends_with("Content-Length: 2\r\n\r\n{}"));
    }
}
