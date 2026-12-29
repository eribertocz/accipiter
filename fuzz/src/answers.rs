//! What a door may answer to garbage: a success, or an error with a code (TST-2.13).

use serde_json::Value;

use crate::{INTERNAL, check_code, forbid};

const START: &[u8] = b"HTTP/1.1 ";
const END_OF_HEAD: &[u8] = b"\r\n\r\n";

/// The status that `/readyz` answers alone, without a body (API-9.2).
const NOT_READY: u16 = 503;

/// The media type of an error of a door.
const PROBLEM: &str = "application/problem+json";

/// The media type of a message of the MCP door (MCP-2.1a).
const MESSAGE: &str = "application/json";

/// How the MCP door writes an internal error in the result of a tool, in an answer of one message or
/// of a stream (MCP-6.1). In a text, which a client may have sent, the quotes are escaped.
const INTERNAL_RESULT: &[u8] = b"\"code\":\"ACC_INTERNAL\"";

/// The door that answers.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Api,
    Mcp,
}

/// The header of every answer of the door (API-1.3).
const REQUEST_ID: &str = "accipiter-request-id";

/// One answer: its status, its headers with their names in lower case, and what follows them.
struct Answer<'a> {
    status: u16,
    headers: Vec<(String, String)>,
    rest: &'a [u8],
}

impl Answer<'_> {
    fn header(&self, name: &str) -> Option<&str> {
        let mut headers = self.headers.iter();
        let found = headers.find(|(header, _)| header == name)?;
        Some(&found.1)
    }

    /// How many bytes of `rest` are its body, when its headers say so. The answer to `HEAD` states
    /// the length of a body that it does not carry.
    fn body_length(&self) -> Option<usize> {
        if self.rest.is_empty() || self.rest.starts_with(START) {
            return Some(0);
        }
        let length = self.header("content-length")?.parse::<usize>().ok()?;
        Some(length.min(self.rest.len()))
    }
}

/// The answer at the start of `bytes`, or `None` when its head is not whole.
fn read(bytes: &[u8]) -> Option<Answer<'_>> {
    let text = bytes.strip_prefix(START)?;
    let end = text
        .windows(END_OF_HEAD.len())
        .position(|window| window == END_OF_HEAD)?;
    let head = String::from_utf8_lossy(&text[..end]);
    let mut lines = head.split("\r\n");
    let status = lines.next()?.get(..3)?.parse().ok()?;
    let headers = lines
        .filter_map(|line| line.split_once(": "))
        .map(|(name, value)| (name.to_ascii_lowercase(), value.to_owned()))
        .collect();
    Some(Answer {
        status,
        headers,
        rest: &text[end + END_OF_HEAD.len()..],
    })
}

/// Checks every answer of a connection, in order. After a body whose length no header states, a
/// stream, nothing more is read; nor is an answer that is not HTTP/1.1.
pub(crate) fn check_answers(kind: Kind, mut bytes: &[u8]) {
    let internal = |window: &[u8]| window == INTERNAL_RESULT;
    if kind == Kind::Mcp && bytes.windows(INTERNAL_RESULT.len()).any(internal) {
        check_code(INTERNAL);
    }
    while let Some(answer) = read(bytes) {
        let Some(length) = answer.body_length() else {
            return check(kind, &answer, &[]);
        };
        let (body, next) = answer.rest.split_at(length);
        check(kind, &answer, body);
        bytes = next;
    }
}

/// Stops the target when `answer` is neither a success nor an error with a code.
fn check(kind: Kind, answer: &Answer<'_>, body: &[u8]) {
    if answer.status < 400 {
        return;
    }
    let of_the_door = answer.header(REQUEST_ID).is_some();
    if answer.header("content-type") == Some(PROBLEM) && !body.is_empty() {
        let problem = serde_json::from_slice::<Value>(body).ok();
        let code = problem
            .as_ref()
            .and_then(|problem| problem["code"].as_str());
        match code {
            Some(code) if code.starts_with("ACC_") => check_code(code),
            _ => forbid("an error has no code"),
        }
    } else if kind == Kind::Mcp && of_the_door && answer.header("content-type") == Some(MESSAGE) {
        // An error of the protocol (MCP-6.2); the answer to `HEAD` has no body to read.
        let message = serde_json::from_slice::<Value>(body).ok();
        let code = message.and_then(|message| message["error"]["code"].as_i64());
        if code.is_none() && !body.is_empty() {
            forbid("an error has no code");
        }
    } else if of_the_door && !body.is_empty() {
        forbid("an error is not a problem document");
    } else if of_the_door && answer.status >= 500 && answer.status != NOT_READY {
        forbid("an error has no code");
    } else if !of_the_door && (answer.status >= 500 || !body.is_empty()) {
        // Bytes that are no HTTP request never reach the door: the HTTP library refuses them with
        // a status alone, below 500.
        forbid("an error does not come from the door");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a target says of `answers`, when it stops.
    fn said(answers: &str) -> Option<String> {
        said_of(Kind::Api, answers)
    }

    /// [`said`], of the answers of the door `kind`.
    fn said_of(kind: Kind, answers: &str) -> Option<String> {
        let stopped = std::panic::catch_unwind(|| check_answers(kind, answers.as_bytes())).err()?;
        stopped.downcast_ref::<String>().cloned()
    }

    /// An answer of the MCP door with one message.
    fn message(status: u16, body: &str) -> String {
        problem(status, body).replace(PROBLEM, MESSAGE)
    }

    fn problem(status: u16, body: &str) -> String {
        format!(
            "HTTP/1.1 {status} X\r\nAccipiter-Request-Id: a\r\ncontent-type: {PROBLEM}\r\n\
             content-length: {}\r\n\r\n{body}",
            body.len()
        )
    }

    #[test]
    fn tst_2_13_a_success_and_an_error_with_a_code_are_answers() {
        let success = "HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}";
        let stream = "HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n2\r\n{}\r\n0\r\n\r\n";
        let head = "HTTP/1.1 401 X\r\nAccipiter-Request-Id: a\r\ncontent-length: 9\r\n\r\n";
        let refused = "HTTP/1.1 400 Bad Request\r\ncontent-length: 0\r\n\r\n";
        let error = problem(400, r#"{"code":"ACC_REQ_INVALID"}"#);
        for answers in ["", success, stream, head, refused, &error] {
            assert_eq!(said(answers), None, "{answers}");
        }
    }

    #[test]
    fn tst_2_13_an_internal_error_and_an_error_without_a_code_are_not() {
        let internal = problem(500, r#"{"code":"ACC_INTERNAL"}"#);
        let after_a_success = format!("HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{{}}{internal}");
        let no_code = problem(400, "{}");
        let outside = "HTTP/1.1 500 X\r\ncontent-length: 0\r\n\r\n";
        for (answers, finding) in [
            (internal.as_str(), "the answer is ACC_INTERNAL"),
            (&after_a_success, "the answer is ACC_INTERNAL"),
            (&no_code, "an error has no code"),
            (outside, "an error does not come from the door"),
        ] {
            assert_eq!(said(answers), Some(format!("TST-2.13 forbids: {finding}")));
        }
    }
    #[test]
    fn tst_2_13_an_error_of_the_protocol_is_an_answer_of_the_mcp_door_alone() {
        let error = message(
            400,
            r#"{"error":{"code":-32602,"message":"Invalid params"}}"#,
        );
        let echoed = message(
            400,
            r#"{"error":{"code":-32022,"data":"\"code\":\"ACC_INTERNAL\""}}"#,
        );
        assert_eq!(said_of(Kind::Mcp, &error), None);
        assert_eq!(said_of(Kind::Mcp, &echoed), None);
        let finding = "TST-2.13 forbids: an error is not a problem document";
        assert_eq!(said(&error).as_deref(), Some(finding));
    }

    #[test]
    fn tst_2_13_an_internal_error_in_a_result_of_a_tool_is_not() {
        let result = r#"{"result":{"isError":true,"structuredContent":{"code":"ACC_INTERNAL"}}}"#;
        let stream = format!("HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\ndata: {result}");
        for (answers, finding) in [
            (message(200, result), "the answer is ACC_INTERNAL"),
            (stream, "the answer is ACC_INTERNAL"),
            (message(400, r#"{"error":{}}"#), "an error has no code"),
            (message(400, "not JSON"), "an error has no code"),
        ] {
            let said = said_of(Kind::Mcp, &answers);
            assert_eq!(
                said,
                Some(format!("TST-2.13 forbids: {finding}")),
                "{answers}"
            );
        }
    }
}
