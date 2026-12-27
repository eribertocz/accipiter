//! `POST /v1/receipts/verify` (RCP-6.2a): the body `{"receipt": <compact JWS>}`, and the answer
//! `200` with whether the receipt is valid, its key, whether it is trustworthy and its notices.
//! A receipt that is not trustworthy is an answer, never an error (RCP-4.6).

use accipiter_contracts::codes::ErrorCode;
use accipiter_core::{QueryPath, RequestId};
use accipiter_functions::receipts::{read_receipt, verdict_value};
use accipiter_http::responses::{internal, problem_of, with_body};
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::Map;

/// The media type of the answer.
const JSON: &str = "application/json";

/// The answer of Verify to `body`, for the request `request_id`.
pub(crate) async fn answer(path: &QueryPath, body: &[u8], request_id: RequestId) -> Response {
    let Some(receipt) = read_receipt(body) else {
        return problem_of(ErrorCode::RcpMalformed, request_id, Map::new());
    };
    match path.verify_receipt(&receipt).await {
        Ok(verdict) => match serde_json::to_vec(&verdict_value(&verdict)) {
            Ok(bytes) => with_body(StatusCode::OK, JSON, bytes),
            Err(_) => internal(),
        },
        Err(failure) => problem_of(failure.code(), request_id, Map::new()),
    }
}
