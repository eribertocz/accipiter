//! `accipiter admin`: the administration of a running Accipiter through its API door, with an
//! access token (ADM-1.4).
//!
//! There is no local access that bypasses identity: every command is a request to the API door.
//! The token is read from a file, sent only in the `Authorization` header and never printed.

mod client;

use std::fmt::Write as _;

use accipiter_contracts::canonical::canonical_json;
use accipiter_contracts::codes::ErrorCode;
use serde_json::{Value, json};

use crate::Outcome;
use crate::command_line::{AdminCommand, ModelCommand};
use crate::explain::{TOKEN_FILE_UNREADABLE, read_token};
use client::{AdminRequest, Answer, ExchangeFailure, HttpMethod};

/// The line of a model file that cannot be read as UTF-8 text.
const MODEL_FILE_UNREADABLE: &str = "model file cannot be read\n";

/// The line of a server that cannot be reached (ADM-1.4).
const UNREACHABLE: &str = "ACC_INTERNAL: cannot reach the server\n";

/// The path of the models of the registry (ADM-3).
const MODELS: &str = "/v1/admin/models";

/// Runs `command`: one request to the API door, then its answer on standard output.
pub fn run(command: &AdminCommand) -> Outcome {
    let Some(token) = read_token(&command.token_file) else {
        return Outcome::new(TOKEN_FILE_UNREADABLE.to_owned(), 1);
    };
    let Some(request) = request(&command.models) else {
        return Outcome::new(MODEL_FILE_UNREADABLE.to_owned(), 1);
    };
    let address = command.server.join(&request.path);
    match client::exchange(&address, &request, &token) {
        Ok(answer) => printed(&answer),
        Err(ExchangeFailure::Unreachable) => Outcome::new(UNREACHABLE.to_owned(), 1),
    }
}

/// The request of `models`; `None` when the model file of a registration cannot be read.
fn request(models: &ModelCommand) -> Option<AdminRequest> {
    let on_version = |version: &str, action: &str| AdminRequest {
        method: HttpMethod::Post,
        path: format!("{MODELS}/{}/{action}", path_segment(version)),
        body: None,
    };
    Some(match models {
        ModelCommand::List => AdminRequest {
            method: HttpMethod::Get,
            path: MODELS.to_owned(),
            body: None,
        },
        ModelCommand::Register { file, label } => {
            let model = String::from_utf8(std::fs::read(file).ok()?).ok()?;
            let mut body = json!({ "model": model });
            if let (Some(label), Value::Object(members)) = (label, &mut body) {
                members.insert("label".to_owned(), json!(label));
            }
            AdminRequest {
                method: HttpMethod::Post,
                path: MODELS.to_owned(),
                body: Some(serde_json::to_vec(&body).ok()?),
            }
        }
        ModelCommand::Propose(version) => on_version(version, "propose"),
        ModelCommand::Approve(version) => on_version(version, "approve"),
        ModelCommand::Activate(version) => on_version(version, "activate"),
    })
}

/// `text` as one path segment: every byte other than an unreserved character of RFC 3986 is
/// percent-encoded, so a version never adds a segment to the path.
fn path_segment(text: &str) -> String {
    let mut segment = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            segment.push(char::from(byte));
        } else {
            let _ = write!(segment, "%{byte:02X}");
        }
    }
    segment
}

/// What `answer` prints: a 2xx body as canonical JSON and one line break, exit 0; an error as
/// `<code>: <message>` of its problem document, exit 1 (ADM-1.4).
fn printed(answer: &Answer) -> Outcome {
    let body: Option<Value> = serde_json::from_slice(&answer.body).ok();
    if (200..300).contains(&answer.status) {
        return match body.as_ref().map(canonical_json) {
            Some(Ok(text)) => Outcome::new(format!("{text}\n"), 0),
            _ => internal(),
        };
    }
    let problem = body.as_ref().and_then(|body| {
        let code = body.get("code")?.as_str()?;
        let message = body.get("message")?.as_str()?;
        Some(format!("{code}: {message}\n"))
    });
    problem.map_or_else(internal, |line| Outcome::new(line, 1))
}

/// `ACC_INTERNAL` with its message, for an answer that cannot be read (ERR-1.9).
fn internal() -> Outcome {
    let code = ErrorCode::Internal;
    Outcome::new(format!("{}: {}\n", code.text(), code.message()), 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(status: u16, body: &str) -> Outcome {
        printed(&Answer {
            status,
            body: body.as_bytes().to_vec(),
        })
    }

    #[test]
    fn adm_1_4_a_2xx_body_is_printed_as_canonical_json() {
        let outcome = answer(
            201,
            r#"{ "version": "v", "label": null, "activations": [] }"#,
        );
        assert_eq!(
            outcome.text,
            "{\"activations\":[],\"label\":null,\"version\":\"v\"}\n"
        );
        assert_eq!(outcome.status, 0);
    }

    #[test]
    fn adm_1_4_an_error_prints_the_code_and_message_of_its_problem_document() {
        let body = r#"{"code": "ACC_IDN_TOKEN_INVALID", "message": "The access token is invalid.",
            "status": 401}"#;
        let outcome = answer(401, body);
        assert_eq!(
            outcome.text,
            "ACC_IDN_TOKEN_INVALID: The access token is invalid.\n"
        );
        assert_eq!(outcome.status, 1);
        let unreadable = answer(500, "");
        assert_eq!(
            unreadable.text,
            "ACC_INTERNAL: An unexpected error occurred.\n"
        );
        assert_eq!(unreadable.status, 1);
    }

    #[test]
    fn adm_1_4_a_version_stays_one_path_segment() {
        assert_eq!(path_segment("abc-1.2_~"), "abc-1.2_~");
        assert_eq!(path_segment("../x y"), "..%2Fx%20y");
        let request = request(&ModelCommand::Activate("a/b".to_owned())).unwrap();
        assert_eq!(request.path, "/v1/admin/models/a%2Fb/activate");
    }
}
