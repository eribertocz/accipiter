//! One request over HTTP/1.1 to the replica of the load test, and its whole answer.

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpStream};
use std::time::Duration;

use serde_json::Value;

use super::LoadError;

/// The longest wait for a byte of an answer: longer than any request of the test can take.
const PATIENCE: Duration = Duration::from_secs(300);

/// A request to the replica.
#[derive(Debug, Clone, Copy)]
pub struct Call<'a> {
    /// The method.
    pub method: &'a str,
    /// The path.
    pub path: &'a str,
    /// The access token.
    pub token: &'a str,
    /// The JSON body, if it has one.
    pub body: Option<&'a str>,
}

/// An answer of the replica.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The status code.
    pub status: u16,
    /// The header lines, in lower case.
    pub headers: String,
    /// The body, unchunked.
    pub body: Vec<u8>,
}

impl Answer {
    /// The value of the header `name`, which is in lower case.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        let lines = self.headers.lines();
        lines
            .filter_map(|line| line.split_once(": "))
            .find_map(|(key, value)| (key == name).then_some(value))
    }

    /// The body as JSON; `null` when it is not JSON.
    #[must_use]
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_default()
    }

    /// The code of the error it states, if it is an error with one.
    #[must_use]
    pub fn code(&self) -> Option<String> {
        text_at(&self.json(), "/code").map(str::to_owned)
    }
}

/// The text at the JSON pointer `place` of `document`, if there is one.
#[must_use]
pub fn text_at<'a>(document: &'a Value, place: &str) -> Option<&'a str> {
    document.pointer(place)?.as_str()
}

/// Sends `call` to the port `port` of this machine and reads the whole answer.
///
/// # Errors
///
/// [`LoadError`] when the connection fails or the answer is not HTTP.
pub fn send(port: u16, call: &Call<'_>) -> Result<Answer, LoadError> {
    let failed = |error| LoadError::new(call.path, error);
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).map_err(failed)?;
    stream.set_read_timeout(Some(PATIENCE)).map_err(failed)?;
    let body = call.body.unwrap_or_default();
    let request = format!(
        "{} {} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        call.method,
        call.path,
        call.token,
        body.len()
    );
    stream.write_all(request.as_bytes()).map_err(failed)?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).map_err(failed)?;
    read(&answer).ok_or_else(|| LoadError::new(call.path, "the answer is not whole"))
}

/// The answer that `bytes` hold.
fn read(bytes: &[u8]) -> Option<Answer> {
    let (head, body) = split(bytes, b"\r\n\r\n")?;
    let head = std::str::from_utf8(head).ok()?;
    let (status, headers) = head.split_once("\r\n").unwrap_or((head, ""));
    let answer = Answer {
        status: status.split(' ').nth(1)?.parse().ok()?,
        headers: headers.to_ascii_lowercase(),
        body: Vec::new(),
    };
    let chunked = answer.header("transfer-encoding") == Some("chunked");
    let body = if chunked {
        unchunked(body)?
    } else {
        body.to_vec()
    };
    Some(Answer { body, ..answer })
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
    fn tst_2_10a_a_chunked_answer_is_read_whole_and_a_cut_one_is_not() {
        let whole = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nAccipiter-Request-Id: \
                      A\r\n\r\n3\r\n{\"c\r\n8\r\node\":\"B\"\r\n1\r\n}\r\n0\r\n\r\n";
        let answer = read(whole).unwrap();
        assert_eq!((answer.status, answer.code().as_deref()), (200, Some("B")));
        assert_eq!(answer.header("accipiter-request-id"), Some("a"));
        assert_eq!(read(&whole[..whole.len() - 8]), None);
        let plain = read(b"HTTP/1.1 202 Accepted\r\nContent-Length: 2\r\n\r\n{}").unwrap();
        assert_eq!((plain.status, plain.body), (202, b"{}".to_vec()));
    }
}
