//! `POST /dev/token`: a token of the test issuer, without a token, in development mode only
//! (IDN-12.7).

use accipiter_contracts::canonical::canonical_json;
use accipiter_contracts::codes::ErrorCode;
use accipiter_core::{DevelopmentTokenFailure, RequestId, RequestPath};
use accipiter_functions::RequestBody;
use accipiter_http::form::has_unknown_field;
use accipiter_http::responses::{problem_of, with_body};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde_json::{Map, json};

use accipiter_http::media::is_acceptable;

/// What one request to the token endpoint carries.
pub(crate) struct DevelopmentRequest<'a> {
    pub(crate) headers: &'a HeaderMap,
    pub(crate) query: Option<&'a str>,
    pub(crate) body: RequestBody<'a>,
    pub(crate) request_id: RequestId,
}

/// The answer of the token endpoint.
///
/// The media type of the body follows API-2.8 and the query string API-2.5, as for any route;
/// then 413 for a body over the size limit, 200 with `access_token`, `token_type` and `expires_in` in canonical JSON, or 400
/// `ACC_IDN_DEV_REQUEST_INVALID` for an invalid body.
pub(crate) fn answer(path: &RequestPath, request: &DevelopmentRequest<'_>) -> Response {
    let request_id = request.request_id;
    if !is_acceptable(request.headers, request.body.bytes()) {
        return problem_of(ErrorCode::ApiUnsupportedMediaType, request_id, Map::new());
    }
    if has_unknown_field(request.query, &[]) {
        return problem_of(ErrorCode::ApiUnknownParameter, request_id, Map::new());
    }
    let RequestBody::Read(body) = request.body else {
        return problem_of(ErrorCode::RecRequestTooLarge, request_id, Map::new());
    };
    let issued = match path.issue_development_token(&request_id, body) {
        Ok(issued) => issued,
        Err(DevelopmentTokenFailure::Invalid) => {
            return problem_of(ErrorCode::IdnDevRequestInvalid, request_id, Map::new());
        }
        Err(DevelopmentTokenFailure::Internal) => {
            return problem_of(ErrorCode::Internal, request_id, Map::new());
        }
    };
    let document = json!({
        "access_token": issued.access_token.expose(),
        "token_type": "Bearer",
        "expires_in": issued.expires_in_seconds,
    });
    match canonical_json(&document) {
        Ok(text) => with_body(StatusCode::OK, "application/json", text.into_bytes()),
        Err(_) => problem_of(ErrorCode::Internal, request_id, Map::new()),
    }
}
