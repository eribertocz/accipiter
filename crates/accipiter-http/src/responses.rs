//! Building the responses of the door: problem bodies, bare status codes and the headers every
//! response carries (API-1.3, API-2.7, ERR-3.1).

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::{ErrorClass, ErrorDocument};
use accipiter_contracts::failure::AccipiterError;
use accipiter_core::RequestId;
use axum::body::Body;
use axum::http::header::{ALLOW, CACHE_CONTROL, CONTENT_TYPE, RETRY_AFTER, X_CONTENT_TYPE_OPTIONS};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::Response;
use serde_json::{Map, Value};

use crate::problem::problem;

/// The header that carries the `request_id` (API-1.3).
const REQUEST_ID: HeaderName = HeaderName::from_static("accipiter-request-id");

/// A response with `status` and no body.
#[must_use]
pub fn bare(status: StatusCode) -> Response {
    let mut response = Response::default();
    *response.status_mut() = status;
    response
}

/// A response with the error status `status` and no body, marked with the class of its error,
/// which the request count reads (OPS-5.4).
#[must_use]
pub fn bare_error(status: StatusCode, class: ErrorClass) -> Response {
    let mut response = bare(status);
    response.extensions_mut().insert(class);
    response
}

/// A response with `status`, the media type `media_type` and `body`.
pub fn with_body(status: StatusCode, media_type: &'static str, body: Vec<u8>) -> Response {
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static(media_type));
    response
}

/// The response `status` with the JSON body `content`.
#[must_use]
pub fn json_response(status: StatusCode, content: &Value) -> Response {
    match serde_json::to_vec(content) {
        Ok(bytes) => with_body(status, "application/json", bytes),
        Err(_) => internal(),
    }
}

/// The problem response of `code` for `request_id`, with the `additional` members of the
/// error document (ERR-3.1).
#[must_use]
pub fn problem_of(
    code: ErrorCode,
    request_id: RequestId,
    additional: Map<String, Value>,
) -> Response {
    rendered(AccipiterError::new(code, request_id), additional)
}

/// The problem response of `error`, with the `additional` members of its document, marked with
/// the class of its error (OPS-5.4). A document that cannot be rendered answers 500 without a
/// body.
#[must_use]
pub fn rendered(error: AccipiterError, additional: Map<String, Value>) -> Response {
    let Ok(mut document) = error.document() else {
        return internal();
    };
    document.additional.extend(additional);
    document_response(&document)
}

/// The problem response of `document`, marked with the class of its error (OPS-5.4), with
/// `Retry-After` when the document has `retry_after_seconds` (ERR-2.4). A document that cannot
/// be rendered answers 500 without a body.
pub fn document_response(document: &ErrorDocument) -> Response {
    match problem(document) {
        Ok(rendered) => {
            let status =
                StatusCode::from_u16(rendered.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
            let mut response = with_body(status, rendered.media_type, rendered.body);
            response.extensions_mut().insert(document.class);
            if let Some(seconds) = document.retry_after_seconds {
                response
                    .headers_mut()
                    .insert(RETRY_AFTER, HeaderValue::from(seconds));
            }
            response
        }
        Err(_) => internal(),
    }
}

/// The answer 405, with the names of the methods of the path in `Allow` (RFC 9110, section
/// 15.5.6).
#[must_use]
pub fn method_not_allowed(methods: &[&str], request_id: RequestId) -> Response {
    let mut response = problem_of(ErrorCode::ApiMethodNotAllowed, request_id, Map::new());
    if let Ok(value) = HeaderValue::from_str(&methods.join(", ")) {
        response.headers_mut().insert(ALLOW, value);
    }
    response
}

/// The answer 500 without a body.
#[must_use]
pub fn internal() -> Response {
    bare_error(StatusCode::INTERNAL_SERVER_ERROR, ErrorClass::Internal)
}

/// Adds the headers every response carries: `Accipiter-Request-Id` when there is one (API-1.3),
/// `Cache-Control: no-store` and `X-Content-Type-Options: nosniff` (API-2.7).
pub fn finish(response: &mut Response, request_id: Option<RequestId>) {
    let headers = response.headers_mut();
    if let Some(value) = request_id.and_then(|id| HeaderValue::from_str(&id.to_string()).ok()) {
        headers.insert(REQUEST_ID, value);
    }
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
}
