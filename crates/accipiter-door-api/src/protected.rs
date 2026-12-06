//! The requests that require a token: identity first, then the path, the method and the checks
//! of the function (IDN-1.2, API-2.9, API-2.11), then the function itself.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door as DoorName;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::failure::AccipiterError;
use accipiter_core::{
    AuthenticationFailure, Identity, PresentedToken, QueryPath, Received, RequestId, RequestPath,
};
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

/// How a request is authenticated: a query through the data request path, which records every
/// rejection in the audit log (REC-11.1, AUD-2.2); any other function through the first stages.
enum Caller<'a> {
    Query(&'a Arc<QueryPath>, Received),
    Other(&'a RequestPath),
}

impl<'a> Caller<'a> {
    /// The caller of a request to the function `served`.
    fn of(door: &Door<'a>, served: Option<ServedFunction>, request_id: RequestId) -> Self {
        if served == Some(ServedFunction::Query) {
            let received = door
                .query
                .received(request_id, DoorName::Api, Purpose::Query);
            Self::Query(door.query, received)
        } else {
            Self::Other(door.path)
        }
    }

    async fn identify(
        &self,
        request_id: RequestId,
        origin: IpAddr,
        presented: PresentedToken,
    ) -> Result<Identity, AuthenticationFailure> {
        match self {
            Self::Query(query, received) => query.identify(received, origin, presented).await,
            Self::Other(path) => path.authenticate(&request_id, origin, presented),
        }
    }

    /// The answer `code`, recorded in the audit log for a query (REC-11.1).
    async fn refuse(
        &self,
        identity: &Identity,
        code: ErrorCode,
        request_id: RequestId,
    ) -> Response {
        if let Self::Query(query, received) = self
            && let Ok(document) = AccipiterError::new(code, request_id).document()
        {
            query
                .record_rejected(received, Some(identity), &document)
                .await;
        }
        problem_of(code, request_id, Map::new())
    }

    async fn require_scopes(
        &self,
        request_id: RequestId,
        identity: &Identity,
        route: Route,
    ) -> bool {
        match self {
            Self::Query(query, received) => query
                .require_scopes(received, identity, route.scopes())
                .await
                .is_ok(),
            Self::Other(path) => path
                .require_scopes(&request_id, identity, route.scopes())
                .is_ok(),
        }
    }
}

/// The answer to a request that requires a token.
///
/// The checks run in this order, and the first one that fails answers: the brake, the location
/// of the token, the token (in the core); then an unknown path (404) or method (405); then, for a
/// function of the table, the media type of the body, the query parameters and the scopes; then a
/// function this version serves answers, and any other one 501 (API-2.11).
pub(crate) async fn answer(door: &Door<'_>, request: &ProtectedRequest<'_>) -> Response {
    let origin = network_origin(request.headers, door.forwarded_for, request.peer);
    let bound = BoundRequest {
        method: request.method,
        uri: format!("{}{}", door.metadata.origin(), request.path),
    };
    let body = request.body.bytes();
    let presented = presented_token(request.headers, request.query, body, bound);
    let (scopes, served) = match request.target {
        Target::Route(route) => (route.scopes(), ServedFunction::of(*route)),
        Target::WrongMethod(_) | Target::Unknown | Target::DevelopmentToken => (&[][..], None),
    };
    let caller = Caller::of(door, served, request.request_id);
    let address = door.metadata.address();
    let identity = match caller.identify(request.request_id, origin, presented).await {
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
    if !is_acceptable(request.headers, body) {
        let code = ErrorCode::ApiUnsupportedMediaType;
        return caller.refuse(&identity, code, request.request_id).await;
    }
    if has_unknown_field(request.query, route.query_parameters()) {
        let code = ErrorCode::ApiUnknownParameter;
        return caller.refuse(&identity, code, request.request_id).await;
    }
    if !caller
        .require_scopes(request.request_id, &identity, route)
        .await
    {
        return scope_insufficient(request.request_id, route.scopes(), address);
    }
    serve(door, request, &caller, &identity, route).await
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
            crate::request_status::status(door.query, identity, request.path, request.request_id)
                .await
        }
        (Some(ServedFunction::CancelRequest), _) => {
            crate::request_status::cancel(door.query, identity, request.path, request.request_id)
                .await
        }
        (Some(ServedFunction::Receipt), _) => {
            crate::receipt::answer(door.query, identity, request.path, request.request_id).await
        }
        (Some(ServedFunction::Description), _) => crate::description::answer(),
        _ => not_yet_available(route, door.running, request.request_id),
    }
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
