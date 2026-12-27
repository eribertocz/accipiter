//! `GET /v1/requests/{id}` and `DELETE /v1/requests/{id}`: the status of a request and its
//! cancellation, as JSON (API-6.1, API-6.2, ERR-1.7).

use accipiter_contracts::codes::ErrorCode;
use accipiter_core::interfaces::CancelledBy;
use accipiter_core::{
    AdminReceived, CancelAnswer, Identity, QueryPath, RequestId, RequestPlace, RequestStatus,
};
use accipiter_http::responses::{document_response, internal, with_body};
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Value, json};

use crate::request_count::CountedLane;

/// The media type of the status body.
const JSON: &str = "application/json";

/// The prefix of the path before the identifier.
const PREFIX: &str = "/v1/requests/";

/// The codes of the limits of the lane `emergency` (LIM-2.7).
const EMERGENCY_LIMITS: [ErrorCode; 3] = [
    ErrorCode::LimOverloaded,
    ErrorCode::LimRate,
    ErrorCode::LimConcurrency,
];

/// The status of the request the path `request_path` names, for `identity`, answering the
/// request `request_id`: 200 with its body, or the same 404 `ACC_REC_REQUEST_NOT_FOUND` for a
/// request of someone else and an unknown one (ERR-1.7).
pub(crate) async fn status(
    path: &QueryPath,
    identity: &Identity,
    request_path: &str,
    request_id: RequestId,
) -> Response {
    let requested = request_path.strip_prefix(PREFIX).unwrap_or_default();
    match path.request_status(request_id, identity, requested).await {
        Ok(status) => respond(StatusCode::OK, &status),
        Err(document) => document_response(&document),
    }
}

/// The cancellation of the request that the target of `received` names: 202 with its status once
/// the cancellation mark is written, or 200 with the final status of a request that already ended
/// (API-6.2). Cancelling a request of another user is an operation function, which changes the
/// `place` of this one for one of the lane `emergency` (LIM-2.7).
pub(crate) async fn cancel(
    path: &QueryPath,
    identity: &Identity,
    received: &AdminReceived,
    place: &RequestPlace,
) -> Response {
    match path.cancel_request(received, identity, place).await {
        Ok((by, answer)) => {
            let mut response = match answer {
                CancelAnswer::Requested(status) => respond(StatusCode::ACCEPTED, &status),
                CancelAnswer::AlreadyEnded(status) => respond(StatusCode::OK, &status),
            };
            if by == CancelledBy::Operator {
                CountedLane::emergency().mark(&mut response);
            }
            response
        }
        Err(document) => {
            let mut response = document_response(&document);
            // Only the lane `emergency` limits a cancellation.
            let code = document.code.as_str();
            if EMERGENCY_LIMITS.iter().any(|limit| limit.text() == code) {
                CountedLane::emergency().mark(&mut response);
            }
            response
        }
    }
}

/// The response `code` with the body of `status`.
fn respond(code: StatusCode, status: &RequestStatus) -> Response {
    match body(status) {
        Some(bytes) => with_body(code, JSON, bytes),
        None => internal(),
    }
}

/// `{request_id, status, queue_position, rows_sent, bytes_sent, error}` (API-6.1), where
/// `queue_position` is `null` unless the request is `queued` (LIM-11.2).
fn body(status: &RequestStatus) -> Option<Vec<u8>> {
    let error = match status.state.error() {
        Some(document) => serde_json::to_value(document).ok()?,
        None => Value::Null,
    };
    let content = json!({
        "request_id": status.request_id.to_string(),
        "status": status.state.name(),
        "queue_position": status.state.queue_position(),
        "rows_sent": status.rows_sent,
        "bytes_sent": status.bytes_sent,
        "error": error,
    });
    serde_json::to_vec(&content).ok()
}
