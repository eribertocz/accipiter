//! `GET /v1/receipts/{id}`: the signed receipt of an `arrow` result, for the identity that made
//! the request only (API-4.2, ERR-1.7).

use accipiter_core::{Identity, QueryPath, RequestId};
use accipiter_http::responses::{document_response, with_body};
use axum::http::StatusCode;
use axum::response::Response;

/// The media type of a compact JWS (RFC 7515, section 9.2.1).
const JOSE: &str = "application/jose";

/// The prefix of the path before the identifier.
const PREFIX: &str = "/v1/receipts/";

/// The receipt the path `path` names, for `identity`, answering the request `request_id`. An
/// unknown identifier and a receipt of another identity answer the same 404
/// `ACC_RCP_NOT_FOUND`, with the same body but for the `request_id` of the reading (ERR-1.7).
pub(crate) async fn answer(
    path: &QueryPath,
    identity: &Identity,
    request_path: &str,
    request_id: RequestId,
) -> Response {
    let requested = request_path.strip_prefix(PREFIX).unwrap_or_default();
    match path.kept_receipt(request_id, identity, requested).await {
        Ok(receipt) => with_body(StatusCode::OK, JOSE, receipt.as_str().as_bytes().to_vec()),
        Err(document) => document_response(&document),
    }
}
