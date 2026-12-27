//! The responses of identity: no token, an invalid token, an insufficient scope and the brake
//! (IDN-11.3 to IDN-11.5, IDN-11.7, ERR-3.4).

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::failure::AccipiterError;
use accipiter_core::{AuthenticationFailure, RequestId, Scope};
use axum::http::HeaderValue;
use axum::http::header::{RETRY_AFTER, WWW_AUTHENTICATE};
use axum::response::Response;
use serde_json::Map;

use crate::responses::{problem_of, rendered};

/// The response to a request that was not authenticated.
///
/// `scopes` are those of the function the request names, empty for an unknown path; the
/// address is that of the protected resource metadata. The client never learns which check
/// failed (IDN-11.4).
pub(crate) fn authentication_failure(
    failure: AuthenticationFailure,
    request_id: RequestId,
    scopes: &[Scope],
    metadata_address: &str,
) -> Response {
    match failure {
        AuthenticationFailure::TooManyFailures {
            retry_after_seconds,
        } => {
            let error = AccipiterError::new(ErrorCode::IdnTooManyFailures, request_id)
                .with_retry_after_seconds(retry_after_seconds);
            let mut response = rendered(error, Map::new());
            response
                .headers_mut()
                .insert(RETRY_AFTER, HeaderValue::from(retry_after_seconds));
            response
        }
        AuthenticationFailure::TokenMissing => {
            let scope = scope_parameter(scopes)
                .map_or_else(String::new, |scope| format!(", scope=\"{scope}\""));
            let challenge = format!("Bearer resource_metadata=\"{metadata_address}\"{scope}");
            challenged(ErrorCode::IdnTokenMissing, request_id, &challenge)
        }
        AuthenticationFailure::TokenInvalid => {
            let challenge =
                format!("Bearer error=\"invalid_token\", resource_metadata=\"{metadata_address}\"");
            challenged(ErrorCode::IdnTokenInvalid, request_id, &challenge)
        }
    }
}

/// The response 403 to a token without every scope of the function (IDN-11.5).
pub(crate) fn scope_insufficient(
    request_id: RequestId,
    scopes: &[Scope],
    metadata_address: &str,
) -> Response {
    let scope = scope_parameter(scopes).unwrap_or_default();
    let challenge = format!(
        "Bearer error=\"insufficient_scope\", scope=\"{scope}\", \
         resource_metadata=\"{metadata_address}\""
    );
    challenged(ErrorCode::IdnScopeInsufficient, request_id, &challenge)
}

/// The scopes separated by one space, in their order; `None` when there is none (IDN-11.3).
fn scope_parameter(scopes: &[Scope]) -> Option<String> {
    let names: Vec<&str> = scopes.iter().map(|scope| scope.name()).collect();
    (!names.is_empty()).then(|| names.join(" "))
}

/// The problem response of `code` with the challenge `challenge` in `WWW-Authenticate`.
fn challenged(code: ErrorCode, request_id: RequestId, challenge: &str) -> Response {
    let mut response = problem_of(code, request_id, Map::new());
    if let Ok(value) = HeaderValue::from_str(challenge) {
        response.headers_mut().insert(WWW_AUTHENTICATE, value);
    }
    response
}
