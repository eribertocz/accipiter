//! `GET /v1/receipts/{id}/full`, `GET /v1/receipts/{id}/technical` and
//! `POST /v1/receipts/compare` (RCP-6.4a, RCP-6.5a, RCP-6.7a): the door reads the identifier or
//! the body and writes the answer the core builds as JSON. The core regenerates, compares and
//! records the read before the answer is delivered (RCP-6.6).

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_core::{AuditCaller, Identity, QueryPath, RequestId};
use accipiter_functions::receipts::read_comparison;
use accipiter_http::responses::{document_response, internal, problem_of, with_body};
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Map, Value};

use crate::served::ServedFunction;

/// The media type of every answer.
const JSON: &str = "application/json";

/// The prefix of the path before the identifier.
const PREFIX: &str = "/v1/receipts/";

/// One request for a detailed level or a comparison, as the door received it.
pub(crate) struct LevelCall<'a> {
    pub(crate) path: &'a QueryPath,
    pub(crate) identity: &'a Identity,
    pub(crate) function: ServedFunction,
    pub(crate) request_path: &'a str,
    pub(crate) body: &'a [u8],
    pub(crate) request_id: RequestId,
}

/// The answer of `call`.
pub(crate) async fn answer(call: &LevelCall<'_>) -> Response {
    let caller = AuditCaller {
        request_id: call.request_id,
        door: Door::Api,
        identity: call.identity,
    };
    let answer = match call.function {
        ServedFunction::FullReceipt => {
            let requested = identifier(call.request_path, "/full");
            call.path.full_receipt(caller, requested).await
        }
        ServedFunction::TechnicalReceipt => {
            let requested = identifier(call.request_path, "/technical");
            call.path.technical_receipt(caller, requested).await
        }
        _ => {
            let Some(comparison) = read_comparison(call.body) else {
                return problem_of(ErrorCode::RcpMalformed, call.request_id, Map::new());
            };
            call.path.compare_receipts(caller, &comparison).await
        }
    };
    respond(answer)
}

/// The identifier between [`PREFIX`] and `suffix` in `request_path`.
fn identifier<'a>(request_path: &'a str, suffix: &str) -> &'a str {
    request_path
        .strip_prefix(PREFIX)
        .and_then(|rest| rest.strip_suffix(suffix))
        .unwrap_or_default()
}

/// The answer `200` with `answer` as JSON, or the error document of the failure.
fn respond(answer: Result<Map<String, Value>, Box<ErrorDocument>>) -> Response {
    match answer {
        Ok(answer) => match serde_json::to_vec(&answer) {
            Ok(bytes) => with_body(StatusCode::OK, JSON, bytes),
            Err(_) => internal(),
        },
        Err(document) => document_response(&document),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rcp_6_4a_the_identifier_is_read_between_the_prefix_and_the_level() {
        assert_eq!(identifier("/v1/receipts/abc/full", "/full"), "abc");
        assert_eq!(
            identifier("/v1/receipts/abc/technical", "/technical"),
            "abc"
        );
    }
}
