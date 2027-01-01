//! The comparison of an answer with what its step expects (CFS-3.3 to CFS-3.9). Each difference
//! is one line that says where it is, never a value of a result.

pub mod audit;
pub mod document;
pub mod rows;

use serde_json::Value;

use crate::case::{Expect, Registered, Status};
use crate::live::doors::Reply;
use crate::select::{Variables, replaced, selected};

/// Where the fingerprint of the result is in the answer to a question (RCP-3).
pub const FINGERPRINT: &str = "$.receipt.result.fingerprint";

/// The HTTP status of each class (the table of ERR-3).
const STATUS_OF_CLASS: [(&str, u16); 15] = [
    ("invalid_request", 400),
    ("unauthenticated", 401),
    ("forbidden", 403),
    ("not_found", 404),
    ("conflict", 409),
    ("cancelled", 409),
    ("gone", 410),
    ("too_large", 413),
    ("invalid_query", 422),
    ("result_limit", 422),
    ("rate_limited", 429),
    ("internal", 500),
    ("not_implemented", 501),
    ("unavailable", 503),
    ("timeout", 504),
];

/// The headers that differ in every answer: the instant of the connection, which is not of the
/// clock of the case, and the identifier of the request.
const CHANGING_HEADERS: [&str; 2] = ["date", "accipiter-request-id"];

/// How `reply` differs from `expect` in its status, rows, fingerprint and document.
///
/// `variables` are those saved by the steps before it.
#[must_use]
pub fn differences(expect: &Expect, reply: &Reply, variables: &Variables) -> Vec<String> {
    let mut found = status(&expect.status, reply);
    if let Some(expected) = &expect.rows {
        found.extend(rows::differences(expected, &reply.document));
    }
    if let Some(expected) = &expect.fingerprint {
        found.extend(fingerprint(expected, &reply.document, variables));
    }
    if let Some(expected) = &expect.document {
        found.extend(match replaced(expected, variables) {
            Ok(expected) => document::differences(&expected, &reply.document),
            Err(name) => vec![format!("document: no step saved `{name}`")],
        });
    }
    found
}

/// The status is the one expected, and an error has the class of its code and the HTTP status of
/// its class (CFS-3.3). An error inside an answer of the protocol, as at the MCP door, has no
/// HTTP status of its own.
fn status(expected: &Status, reply: &Reply) -> Vec<String> {
    let (code, registered) = match (expected, &reply.error) {
        (Status::Ok, None) => return Vec::new(),
        (Status::Ok, Some((found, _))) => return vec![format!("status: {found} instead of ok")],
        (Status::Error { code, .. }, None) => {
            return vec![format!("status: ok instead of {code}")];
        }
        (Status::Error { code, registered }, Some(_)) => (code, registered.as_ref()),
    };
    let (found, class) = reply.error.clone().unwrap_or_default();
    if found != *code {
        return vec![format!("status: {found} instead of {code}")];
    }
    let mut differences = Vec::new();
    if let Some(Registered { class: stated, .. }) = registered
        && *stated != class
    {
        differences.push(format!("status: the class is {class} instead of {stated}"));
    }
    let own = registered.and_then(|registered| registered.http_status);
    let of_class = STATUS_OF_CLASS.iter().find(|(name, _)| *name == class);
    let http = own.or_else(|| of_class.map(|(_, status)| *status));
    if reply.is_problem() && http != Some(reply.answer.status) {
        let status = reply.answer.status;
        differences.push(format!("status: HTTP {status} is not that of its class"));
    }
    differences
}

/// The fingerprint of the result is the one expected.
fn fingerprint(expected: &Value, document: &Value, variables: &Variables) -> Option<String> {
    let expected = match replaced(expected, variables) {
        Ok(expected) => expected,
        Err(name) => return Some(format!("fingerprint: no step saved `{name}`")),
    };
    match selected(document, FINGERPRINT) {
        None => Some("fingerprint: the answer has none".to_owned()),
        Some(found) if found == expected => None,
        Some(_) => Some("fingerprint: another than the expected one".to_owned()),
    }
}

/// Where `reply` differs from `other`, which are byte-identical except for the identifier of the
/// request (CFS-3.9, TST-2.5).
#[must_use]
pub fn identical(reply: &Reply, other: &Reply, other_step: &str) -> Vec<String> {
    let comparable = |reply: &Reply| {
        let id = reply.request_id().unwrap_or_default().to_owned();
        let headers: Vec<(String, String)> = reply
            .answer
            .headers
            .iter()
            .filter(|(name, _)| !CHANGING_HEADERS.contains(&name.as_str()))
            .cloned()
            .collect();
        (headers, without(&reply.answer.body, id.as_bytes()))
    };
    let (headers, body) = comparable(reply);
    let (other_headers, other_body) = comparable(other);
    let differs = [
        ("HTTP status", reply.answer.status != other.answer.status),
        ("headers", headers != other_headers),
        ("body", body != other_body),
    ];
    let parts = differs.into_iter().filter(|(_, differs)| *differs);
    parts
        .map(|(part, _)| format!("identical_to: another {part} than that of `{other_step}`"))
        .collect()
}

/// `bytes` with every occurrence of `text` removed.
fn without(bytes: &[u8], text: &[u8]) -> Vec<u8> {
    if text.is_empty() {
        return bytes.to_vec();
    }
    let mut kept = Vec::new();
    let mut rest = bytes;
    while let Some((first, after)) = rest.split_first() {
        if let Some(next) = rest.strip_prefix(text) {
            rest = next;
        } else {
            kept.push(*first);
            rest = after;
        }
    }
    kept
}

/// Which of `texts` appear in `place`, whose text is `content` (CFS-3.7). A text is named by its
/// position, because it may be a secret.
#[must_use]
pub fn present(texts: &[String], place: &str, content: &[u8]) -> Vec<String> {
    let holds = |text: &&String| {
        let text = text.as_bytes();
        !text.is_empty() && content.windows(text.len()).any(|window| window == text)
    };
    let found = texts.iter().enumerate();
    let found = found.filter(|(_, text)| holds(text));
    found
        .map(|(index, _)| format!("absent[{index}]: {place} holds it"))
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::live::http::Answer;

    /// No difference.
    const NONE: [&str; 0] = [];

    /// An answer of the API door with the error `code` of `class`, for the request `id`.
    fn refusal(status: u16, code: &str, class: &str, id: &str) -> Reply {
        let document = json!({"code": code, "class": class, "request_id": id});
        let header = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        Reply {
            answer: Answer {
                status,
                headers: vec![
                    header("content-type", "application/problem+json"),
                    header("accipiter-request-id", id),
                ],
                body: document.to_string().into_bytes(),
            },
            document,
            error: Some((code.to_owned(), class.to_owned())),
        }
    }

    fn expected(code: &str, class: &str) -> Expect {
        Expect {
            status: Status::Error {
                code: code.to_owned(),
                registered: Some(Registered {
                    class: class.to_owned(),
                    http_status: None,
                }),
            },
            ..Expect::default()
        }
    }

    #[test]
    fn cfs_3_3_the_code_its_class_and_its_http_status_are_checked() {
        let found = |expect: &Expect, reply: &Reply| differences(expect, reply, &Variables::new());
        let gone = refusal(410, "CODE_A", "gone", "r");
        assert_eq!(found(&expected("CODE_A", "gone"), &gone), NONE);
        let other = ["status: CODE_A instead of CODE_B"];
        assert_eq!(found(&expected("CODE_B", "gone"), &gone), other);
        assert_eq!(
            found(&Expect::default(), &gone),
            ["status: CODE_A instead of ok"]
        );
        let class = ["status: the class is gone instead of conflict"];
        assert_eq!(found(&expected("CODE_A", "conflict"), &gone), class);
        let wrong = refusal(400, "CODE_A", "gone", "r");
        let http = ["status: HTTP 400 is not that of its class"];
        assert_eq!(found(&expected("CODE_A", "gone"), &wrong), http);
    }

    #[test]
    fn cfs_3_9_two_answers_are_identical_apart_from_their_request() {
        let first = refusal(404, "CODE_A", "not_found", "r-1");
        let second = refusal(404, "CODE_A", "not_found", "r-2");
        assert_eq!(identical(&second, &first, "a"), NONE);
        let other = refusal(404, "CODE_B", "not_found", "r-2");
        let body = ["identical_to: another body than that of `a`"];
        assert_eq!(identical(&other, &first, "a"), body);
    }

    #[test]
    fn cfs_3_7_a_text_that_appears_is_named_by_its_place() {
        let texts = ["gold.".to_owned(), "x".to_owned()];
        let found = present(&texts, "the answer", b"from gold.sales");
        assert_eq!(found, ["absent[0]: the answer holds it"]);
    }

    #[test]
    fn cfs_3_3_the_fingerprint_is_that_of_the_receipt() {
        let document = json!({"receipt": {"result": {"fingerprint": "f"}}});
        let variables = Variables::from([("fp".to_owned(), json!("f"))]);
        assert_eq!(fingerprint(&json!("${fp}"), &document, &variables), None);
        let other = fingerprint(&json!("g"), &document, &variables);
        assert_eq!(
            other.as_deref(),
            Some("fingerprint: another than the expected one")
        );
        let unsaved = fingerprint(&json!("${no}"), &document, &variables);
        assert_eq!(unsaved.as_deref(), Some("fingerprint: no step saved `no`"));
    }
}
