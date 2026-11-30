//! The requests that require a token: identity first, then the path, the method and the checks
//! of the function (IDN-1.2, API-2.9, API-2.11).

use std::net::SocketAddr;

use accipiter_contracts::codes::ErrorCode;
use accipiter_core::{RequestId, RequestPath};
use axum::http::header::ALLOW;
use axum::http::{HeaderMap, HeaderValue};
use axum::response::Response;
use serde_json::Map;

use crate::form::has_unknown_field;
use crate::identity_responses::{authentication_failure, scope_insufficient};
use crate::later::not_yet_available;
use crate::matching::Target;
use crate::media::is_acceptable;
use crate::network_origin::network_origin;
use crate::presented::{BoundRequest, presented_token};
use crate::responses::problem_of;
use crate::route::{Method, Version};
use crate::settings::{ForwardedForHeader, ResourceMetadata};

/// What the door knows that a request requiring a token needs.
pub(crate) struct Door<'a> {
    pub(crate) path: &'a RequestPath,
    pub(crate) forwarded_for: Option<&'a ForwardedForHeader>,
    pub(crate) metadata: &'a ResourceMetadata,
    pub(crate) running: Version,
}

/// What one request requiring a token carries.
pub(crate) struct ProtectedRequest<'a> {
    pub(crate) target: &'a Target,
    pub(crate) method: &'a str,
    pub(crate) path: &'a str,
    pub(crate) headers: &'a HeaderMap,
    pub(crate) query: Option<&'a str>,
    pub(crate) body: &'a [u8],
    pub(crate) peer: SocketAddr,
    pub(crate) request_id: RequestId,
}

/// The answer to a request that requires a token.
///
/// The checks run in this order, and the first one that fails answers: the brake, the location
/// of the token, the token (in the core); then an unknown path (404) or method (405); then, for a
/// function of a later version, the media type of the body, the query parameters, the scopes and
/// 501 (API-2.11).
pub(crate) fn answer(door: &Door<'_>, request: &ProtectedRequest<'_>) -> Response {
    let origin = network_origin(request.headers, door.forwarded_for, request.peer);
    let bound = BoundRequest {
        method: request.method,
        uri: format!("{}{}", door.metadata.origin(), request.path),
    };
    let presented = presented_token(request.headers, request.query, request.body, bound);
    let scopes = match request.target {
        Target::Route(route) => route.scopes(),
        Target::WrongMethod(_) | Target::Unknown | Target::DevelopmentToken => &[],
    };
    let address = door.metadata.address();
    let identity = match door
        .path
        .authenticate(&request.request_id, origin, presented)
    {
        Ok(identity) => identity,
        Err(failure) => {
            return authentication_failure(failure, request.request_id, scopes, address);
        }
    };
    let route = match request.target {
        Target::Unknown | Target::DevelopmentToken => {
            return problem_of(ErrorCode::ApiNotFound, request.request_id, Map::new());
        }
        Target::WrongMethod(methods) => return method_not_allowed(methods, request.request_id),
        Target::Route(route) => *route,
    };
    if !is_acceptable(request.headers, request.body) {
        let code = ErrorCode::ApiUnsupportedMediaType;
        return problem_of(code, request.request_id, Map::new());
    }
    if has_unknown_field(request.query, route.query_parameters()) {
        let code = ErrorCode::ApiUnknownParameter;
        return problem_of(code, request.request_id, Map::new());
    }
    let required = door
        .path
        .require_scopes(&request.request_id, &identity, route.scopes());
    if required.is_err() {
        return scope_insufficient(request.request_id, route.scopes(), address);
    }
    not_yet_available(route, door.running, request.request_id)
}

/// The answer 405, with the methods of the path in `Allow` (RFC 9110, section 15.5.6).
fn method_not_allowed(methods: &[Method], request_id: RequestId) -> Response {
    let mut response = problem_of(ErrorCode::ApiMethodNotAllowed, request_id, Map::new());
    let names: Vec<&str> = methods.iter().map(|method| method.http_name()).collect();
    if let Ok(value) = HeaderValue::from_str(&names.join(", ")) {
        response.headers_mut().insert(ALLOW, value);
    }
    response
}
