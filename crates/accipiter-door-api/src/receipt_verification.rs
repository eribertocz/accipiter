//! `POST /v1/receipts/verify` (RCP-6.2a): the body `{"receipt": <compact JWS>}`, and the answer
//! `200` with whether the receipt is valid, its key, whether it is trustworthy and its notices.
//! A receipt that is not trustworthy is an answer, never an error (RCP-4.6).

use accipiter_contracts::codes::ErrorCode;
use accipiter_core::{QueryPath, ReceiptVerdict, RequestId};
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Map, Value, json};

use crate::responses::{internal, problem_of, with_body};

/// The media type of the answer.
const JSON: &str = "application/json";

/// The answer of Verify to `body`, for the request `request_id`.
pub(crate) async fn answer(path: &QueryPath, body: &[u8], request_id: RequestId) -> Response {
    let Some(receipt) = receipt(body) else {
        return problem_of(ErrorCode::RcpMalformed, request_id, Map::new());
    };
    match path.verify_receipt(&receipt).await {
        Ok(verdict) => match serde_json::to_vec(&content(&verdict)) {
            Ok(bytes) => with_body(StatusCode::OK, JSON, bytes),
            Err(_) => internal(),
        },
        Err(failure) => problem_of(failure.code(), request_id, Map::new()),
    }
}

/// The receipt of a body that is exactly the object `{"receipt": <string>}`; `None` for any
/// other body, which answers `ACC_RCP_MALFORMED` (RCP-6.2a).
fn receipt(body: &[u8]) -> Option<String> {
    let Value::Object(mut members) = serde_json::from_slice(body).ok()? else {
        return None;
    };
    match (members.len(), members.remove("receipt")) {
        (1, Some(Value::String(receipt))) => Some(receipt),
        _ => None,
    }
}

/// The answer object of RCP-6.2a. A receipt that is not valid has every member `null` but
/// `valid` and `reason`.
fn content(verdict: &ReceiptVerdict) -> Value {
    match verdict {
        ReceiptVerdict::Invalid(reason) => json!({
            "valid": false,
            "reason": reason.name(),
            "receipt_id": null,
            "key": null,
            "trustworthy": null,
            "notices": null,
        }),
        ReceiptVerdict::Valid {
            receipt_id,
            kid,
            in_force,
            notices,
        } => json!({
            "valid": true,
            "reason": null,
            "receipt_id": receipt_id,
            "key": { "kid": kid, "in_force": in_force },
            "trustworthy": verdict.is_trustworthy(),
            "notices": notices.iter().map(|notice| notice.name()).collect::<Vec<_>>(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use accipiter_core::{InvalidReceipt, VerifyNotice};

    use super::*;

    #[test]
    fn rcp_6_2a_only_the_object_with_one_string_receipt_is_read() {
        assert_eq!(receipt(br#"{"receipt":"a.b.c"}"#).as_deref(), Some("a.b.c"));
        for body in [
            &b""[..],
            b"{}",
            b"[]",
            br#"{"receipt":1}"#,
            br#"{"receipt":"a.b.c","other":1}"#,
            br#""a.b.c""#,
        ] {
            assert_eq!(receipt(body), None);
        }
    }

    #[test]
    fn rcp_6_2a_an_invalid_receipt_answers_its_reason_and_nulls() {
        assert_eq!(
            content(&ReceiptVerdict::Invalid(InvalidReceipt::UnknownKey)),
            json!({
                "valid": false,
                "reason": "unknown_key",
                "receipt_id": null,
                "key": null,
                "trustworthy": null,
                "notices": null,
            })
        );
    }

    #[test]
    fn rcp_6_2a_a_valid_receipt_answers_its_key_and_notices() {
        let verdict = ReceiptVerdict::Valid {
            receipt_id: "r-1".to_owned(),
            kid: "k-1".to_owned(),
            in_force: false,
            notices: vec![VerifyNotice::RepeatUnavailable],
        };
        assert_eq!(
            content(&verdict),
            json!({
                "valid": true,
                "reason": null,
                "receipt_id": "r-1",
                "key": { "kid": "k-1", "in_force": false },
                "trustworthy": false,
                "notices": ["repeat_unavailable"],
            })
        );
    }
}
