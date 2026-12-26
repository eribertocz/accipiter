//! The requests that require a token: identity first, then the path, the method and the checks
//! of the function (IDN-1.2, API-2.9, API-2.11), then the function itself.

use std::net::SocketAddr;
use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_core::{
    DiscoverReceived, Identity, QueryPath, RequestId, RequestPath, RequestPlace, SessionReceived,
};
use axum::http::header::ALLOW;
use axum::http::{HeaderMap, HeaderValue};
use axum::response::Response;
use serde_json::Map;

use crate::caller::Caller;
use crate::form::has_unknown_field;
use crate::identity_responses::{authentication_failure, scope_insufficient};
use crate::later::not_yet_available;
use crate::matching::Target;
use crate::media::is_acceptable;
use crate::network_origin::network_origin;
use crate::presented::{BoundRequest, presented_token};
use crate::request_count::{CountedLane, is_administration};
use crate::responses::{document_response, problem_of};
use crate::route::{Method, Route, Version};
use crate::served::ServedFunction;
use crate::settings::{ForwardedForHeader, ResourceMetadata};

/// What the door knows that a request requiring a token needs.
pub(crate) struct Door<'a> {
    pub(crate) path: &'a RequestPath,
    pub(crate) query: &'a Arc<QueryPath>,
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
    pub(crate) body: RequestBody<'a>,
    pub(crate) peer: SocketAddr,
    pub(crate) request_id: RequestId,
    /// Its place among the requests in progress (LIM-10.1).
    pub(crate) place: &'a RequestPlace,
}

/// The body of a request requiring a token.
#[derive(Clone, Copy)]
pub(crate) enum RequestBody<'a> {
    /// The whole body.
    Read(&'a [u8]),
    /// The body of a query passed the size limit and was not read (REC-2.5).
    TooLarge,
}

impl<'a> RequestBody<'a> {
    /// The bytes read: none for a body over the size limit.
    pub(crate) const fn bytes(self) -> &'a [u8] {
        match self {
            Self::Read(bytes) => bytes,
            Self::TooLarge => &[],
        }
    }
}

/// The answer to a request that requires a token.
///
/// The checks run in this order, and the first one that fails answers: the brake, the location
/// of the token, the token (in the core); then an unknown path (404) or method (405); then, for a
/// function of the table, the media type of the body, the query parameters and the scopes; then,
/// for a function of the lane `emergency`, its places and the limits of its user (LIM-2.7); then a
/// function this version serves answers, and any other one 501 (API-2.11).
pub(crate) async fn answer(door: &Door<'_>, request: &ProtectedRequest<'_>) -> Response {
    let origin = network_origin(request.headers, door.forwarded_for, request.peer);
    let bound = BoundRequest {
        method: request.method,
        uri: format!("{}{}", door.metadata.origin(), request.path),
    };
    let body = request.body.bytes();
    let presented = presented_token(request.headers, request.query, body, bound);
    let route = match request.target {
        Target::Route(route) => Some(*route),
        Target::WrongMethod(_) | Target::Unknown | Target::DevelopmentToken => None,
    };
    let scopes = route.map_or(&[][..], Route::scopes);
    let (path, request_id) = (request.path, request.request_id);
    let caller = Caller::of(door, route, path, request_id, request.place);
    let address = door.metadata.address();
    let identity = match caller.identify(request_id, origin, presented).await {
        Ok(identity) => identity,
        Err(failure) => {
            return authentication_failure(failure, request_id, scopes, address);
        }
    };
    let (mut response, lane) = checked(door, request, &caller, &identity).await;
    lane.mark(&mut response);
    response
}

/// The answer to a request of `identity`, after its token, and the lane it is counted in
/// (OPS-5.4).
async fn checked(
    door: &Door<'_>,
    request: &ProtectedRequest<'_>,
    caller: &Caller<'_>,
    identity: &Identity,
) -> (Response, CountedLane) {
    let own = || CountedLane::of_identity(identity);
    let route = match request.target {
        Target::Unknown | Target::DevelopmentToken => {
            let response = problem_of(ErrorCode::ApiNotFound, request.request_id, Map::new());
            return (response, own());
        }
        Target::WrongMethod(methods) => {
            return (method_not_allowed(methods, request.request_id), own());
        }
        Target::Route(route) => *route,
    };
    let refusal = if !is_acceptable(request.headers, request.body.bytes()) {
        Some(ErrorCode::ApiUnsupportedMediaType)
    } else if has_unknown_field(request.query, route.query_parameters()) {
        Some(ErrorCode::ApiUnknownParameter)
    } else {
        None
    };
    if let Some(code) = refusal {
        return (
            caller.refuse(identity, code, request.request_id).await,
            own(),
        );
    }
    if !caller
        .require_scopes(request.request_id, identity, route)
        .await
    {
        let address = door.metadata.address();
        let response = scope_insufficient(request.request_id, route.scopes(), address);
        return (response, own());
    }
    if is_administration(request.path) {
        let received = crate::admin_models::received(route, request.path, request.request_id);
        let admitted = door
            .query
            .admit_emergency(&received, identity, request.place);
        if let Err(document) = admitted.await {
            return (document_response(&document), CountedLane::emergency());
        }
    }
    let response = serve(door, request, caller, identity, route).await;
    (response, CountedLane::of(identity, request.path))
}

/// The answer of the function of `route`, once every check passed: the function this version
/// serves, or 501 (API-2.11).
async fn serve(
    door: &Door<'_>,
    request: &ProtectedRequest<'_>,
    caller: &Caller<'_>,
    identity: &Identity,
    route: Route,
) -> Response {
    let (path, request_id) = (request.path, request.request_id);
    match (ServedFunction::of(route), caller) {
        (Some(ServedFunction::Query), Caller::Query(query, received)) => {
            let call = crate::query::QueryCall {
                path: query,
                received,
                identity,
                headers: request.headers,
                body: request.body,
            };
            crate::query::answer(&call).await
        }
        (Some(ServedFunction::RequestStatus), _) => {
            crate::request_status::status(door.query, identity, path, request_id).await
        }
        (Some(ServedFunction::CancelRequest), _) => {
            let received = crate::admin_models::received(route, path, request_id);
            crate::request_status::cancel(door.query, identity, &received, request.place).await
        }
        (Some(ServedFunction::Receipt), _) => {
            crate::receipt::answer(door.query, identity, path, request_id).await
        }
        (Some(ServedFunction::Description), _) => crate::description::answer(),
        (Some(ServedFunction::VerifyReceipt), _) => {
            let body = request.body.bytes();
            crate::receipt_verification::answer(door.query, body, request_id).await
        }
        (Some(function), Caller::Session(query, received)) => {
            session(request, identity, function, query, received).await
        }
        (Some(function), Caller::Discover(query, received)) => {
            discover(request, identity, function, query, received).await
        }
        (Some(ServedFunction::ReplicaStatus), Caller::Admin(query, received)) => {
            crate::admin_status::answer(query, received, identity).await
        }
        (Some(function), Caller::Admin(query, received)) if function.is_cache() => {
            crate::admin_cache::answer(query, received, identity, function, request.body).await
        }
        (Some(function), Caller::Admin(query, received)) => {
            crate::admin_models::answer(query, received, identity, function, request.body).await
        }
        (Some(function), _) if function.is_audit_read() || function.is_receipt_level() => {
            read_recorded(door, request, identity, function).await
        }
        _ => not_yet_available(route, door.running, request_id),
    }
}

/// The answer of a session route (SES-3 to SES-5, SES-7.2, RCP-6.8a).
async fn session(
    request: &ProtectedRequest<'_>,
    identity: &Identity,
    function: ServedFunction,
    path: &QueryPath,
    received: &SessionReceived,
) -> Response {
    let call = crate::sessions::SessionCall {
        path,
        received,
        identity,
        function,
        headers: request.headers,
        body: request.body,
    };
    crate::sessions::answer(&call).await
}

/// The answer of a discover function (DIS-1.7a).
async fn discover(
    request: &ProtectedRequest<'_>,
    identity: &Identity,
    function: ServedFunction,
    path: &Arc<QueryPath>,
    received: &DiscoverReceived,
) -> Response {
    if function.is_catalog() {
        let call = crate::catalog::CatalogCall {
            path,
            received,
            identity,
            function,
            headers: request.headers,
            query: request.query,
            body: request.body,
        };
        return crate::catalog::answer(&call).await;
    }
    let call = crate::discover::DiscoverCall {
        path,
        received,
        identity,
        function,
        headers: request.headers,
        body: request.body,
    };
    crate::discover::answer(&call).await
}

/// The answer of a function whose read is recorded before it is delivered: a read of the audit
/// log (AUD-2.4), a detailed level of a receipt or a comparison (RCP-6.6, RCP-6.7a).
async fn read_recorded(
    door: &Door<'_>,
    request: &ProtectedRequest<'_>,
    identity: &Identity,
    function: ServedFunction,
) -> Response {
    if function.is_receipt_level() {
        return receipt_level(door, request, identity, function).await;
    }
    let call = crate::audit_reading::ReadCall {
        path: door.query,
        identity,
        function,
        query: request.query,
        body: request.body.bytes(),
        request_id: request.request_id,
    };
    crate::audit_reading::answer(&call).await
}

/// The answer of a detailed level of a receipt or of a comparison (RCP-6.4a, RCP-6.5a,
/// RCP-6.7a).
async fn receipt_level(
    door: &Door<'_>,
    request: &ProtectedRequest<'_>,
    identity: &Identity,
    function: ServedFunction,
) -> Response {
    let call = crate::receipt_levels::LevelCall {
        path: door.query,
        identity,
        function,
        request_path: request.path,
        body: request.body.bytes(),
        request_id: request.request_id,
    };
    crate::receipt_levels::answer(&call).await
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
