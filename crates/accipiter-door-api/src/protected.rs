//! The requests that require a token: identity first, then the path, the method and the checks
//! of the function (IDN-1.2, API-2.9, API-2.11), then the function itself.

use std::net::SocketAddr;
use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_core::{
    AdminReceived, Identity, QueryPath, Received, RequestId, RequestPath, RequestPlace,
    SessionReceived,
};
use accipiter_functions::RequestBody;
use accipiter_http::form::has_unknown_field;
use accipiter_http::identity_responses::{authentication_failure, scope_insufficient};
use accipiter_http::media::is_acceptable;
use accipiter_http::network_origin;
use accipiter_http::presented::{BoundRequest, presented_token};
use accipiter_http::request_count::RequestCount;
use accipiter_http::responses::{document_response, method_not_allowed, problem_of};
use accipiter_http::{ForwardedForHeader, ResourceMetadata};
use axum::http::HeaderMap;
use axum::response::Response;
use serde_json::Map;

use crate::caller::Caller;
use crate::later::{needs_jobs, not_yet_available};
use crate::matching::Target;
use crate::request_count::{emergency, is_administration};
use crate::route::{Route, Version};
use crate::served::ServedFunction;

/// What the door knows that a request requiring a token needs.
pub(crate) struct Door<'a> {
    pub(crate) path: &'a RequestPath,
    pub(crate) query: &'a Arc<QueryPath>,
    pub(crate) forwarded_for: Option<&'a ForwardedForHeader>,
    pub(crate) metadata: &'a ResourceMetadata,
    /// The bytes of an `arrow` result held before the first one is sent (API-3.5).
    pub(crate) held_bytes: usize,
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
    /// Its count (OPS-5.4).
    pub(crate) count: &'a RequestCount,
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
    request.count.in_lane(identity.lane.clone());
    checked(door, request, &caller, &identity).await
}

/// The answer to a request of `identity`, after its token. An administration function that passed
/// its scopes is counted in the lane `emergency` (LIM-2.7, OPS-5.4).
async fn checked(
    door: &Door<'_>,
    request: &ProtectedRequest<'_>,
    caller: &Caller<'_>,
    identity: &Identity,
) -> Response {
    let route = match request.target {
        Target::Unknown | Target::DevelopmentToken => {
            return problem_of(ErrorCode::ApiNotFound, request.request_id, Map::new());
        }
        Target::WrongMethod(methods) => {
            let names: Vec<&str> = methods.iter().map(|method| method.http_name()).collect();
            return method_not_allowed(&names, request.request_id);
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
        return caller.refuse(identity, code, request.request_id).await;
    }
    if !caller
        .require_scopes(request.request_id, identity, route)
        .await
    {
        let address = door.metadata.address();
        return scope_insufficient(request.request_id, route.scopes(), address);
    }
    if is_administration(request.path) {
        request.count.in_lane(emergency());
        let received = crate::admin_models::received(route, request.path, request.request_id);
        let admitted = door
            .query
            .admit_emergency(&received, identity, request.place);
        if let Err(document) = admitted.await {
            return document_response(&document);
        }
    }
    serve(door, request, caller, identity, route).await
}

/// The answer to a request that passed every check. A body over the size limit is refused by the
/// function that reads it, in its place among its checks, and here for any other one (API-2.8).
/// Without jobs, nothing that stores a result is created (JOB-1.6).
async fn serve(
    door: &Door<'_>,
    request: &ProtectedRequest<'_>,
    caller: &Caller<'_>,
    identity: &Identity,
    route: Route,
) -> Response {
    let without_jobs = needs_jobs(route) && !door.query.offers_jobs();
    let refuses_the_size =
        !without_jobs && ServedFunction::of(route).is_some_and(ServedFunction::refuses_the_size);
    if matches!(request.body, RequestBody::TooLarge) && !refuses_the_size {
        let code = ErrorCode::RecRequestTooLarge;
        return caller.refuse(identity, code, request.request_id).await;
    }
    if without_jobs {
        let code = ErrorCode::JobNotEnabled;
        return caller.refuse(identity, code, request.request_id).await;
    }
    answer_of(door, request, caller, identity, route).await
}

/// The answer of the function of `route`: the one this version serves, or 501 (API-2.11).
async fn answer_of(
    door: &Door<'_>,
    request: &ProtectedRequest<'_>,
    caller: &Caller<'_>,
    identity: &Identity,
    route: Route,
) -> Response {
    let (path, request_id) = (request.path, request.request_id);
    match (ServedFunction::of(route), caller) {
        (Some(function), Caller::Query(query, received)) => {
            over_data(door, request, identity, function, (query, received)).await
        }
        (Some(function), _) if function.is_job_reading() => {
            crate::jobs::answer(door, request, identity, function).await
        }
        (Some(ServedFunction::RequestStatus), _) => {
            crate::request_status::status(door.query, identity, path, request_id).await
        }
        (Some(ServedFunction::CancelRequest), _) => {
            let received = crate::admin_models::received(route, path, request_id);
            crate::request_status::cancel(request, door.query, identity, &received).await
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
            let call = crate::discover::DiscoverCall {
                path: query,
                received,
                identity,
                function,
                headers: request.headers,
                body: request.body,
            };
            discover(request, &call).await
        }
        (Some(function), Caller::Admin(query, received)) => {
            administration(request, identity, function, query, received).await
        }
        (Some(function), _) if function.is_audit_read() || function.is_receipt_level() => {
            read_recorded(door, request, identity, function).await
        }
        _ => not_yet_available(route, door.running, request_id),
    }
}

/// The answer of a query, of the creation of what computes a stored result or of the collection of
/// one (API-3, API-5, JOB-1.2a, JOB-3.1, JOB-5, JOB-6).
async fn over_data(
    door: &Door<'_>,
    request: &ProtectedRequest<'_>,
    identity: &Identity,
    function: ServedFunction,
    (path, received): (&Arc<QueryPath>, &Received),
) -> Response {
    let call = crate::query::QueryCall {
        path,
        received,
        identity,
        headers: request.headers,
        body: request.body,
        held_bytes: door.held_bytes,
    };
    match function {
        ServedFunction::CreateJob => crate::jobs::create(&call).await,
        ServedFunction::CreateExport => crate::jobs::create_export(&call).await,
        ServedFunction::CreatePages => crate::pages::create(&call).await,
        ServedFunction::CreateBatch => crate::pages::create_batch(&call).await,
        function if function.is_collection() => {
            crate::jobs::collect(&call, function, request.path).await
        }
        _ => crate::query::answer(&call).await,
    }
}

/// The answer of an administration function (ADM-3, CCH-10, LIM-11.4a).
async fn administration(
    request: &ProtectedRequest<'_>,
    identity: &Identity,
    function: ServedFunction,
    path: &QueryPath,
    received: &AdminReceived,
) -> Response {
    match function {
        ServedFunction::ReplicaStatus => {
            crate::admin_status::answer(path, received, identity).await
        }
        function if function.is_cache() => {
            crate::admin_cache::answer(path, received, identity, function, request.body).await
        }
        _ => crate::admin_models::answer(path, received, identity, function, request.body).await,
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
    call: &crate::discover::DiscoverCall<'_>,
) -> Response {
    if call.function.is_catalog() {
        let call = crate::catalog::CatalogCall {
            path: call.path,
            received: call.received,
            identity: call.identity,
            function: call.function,
            headers: request.headers,
            query: request.query,
            body: request.body,
        };
        return crate::catalog::answer(&call).await;
    }
    crate::discover::answer(call).await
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
