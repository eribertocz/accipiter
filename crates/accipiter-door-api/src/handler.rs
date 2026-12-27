//! The one handler of the door: every request, from its identifier to its response
//! (API-1.1, API-1.3).

use std::net::SocketAddr;
use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door as DoorName;
use accipiter_core::{QueryPath, RequestKind, RequestPath, RequestPlace};
use accipiter_functions::RequestBody;
use accipiter_http::body::{MAXIMUM_BODY, ReadBody, read_body};
use accipiter_http::cors::{WebOrigin, decorate, is_preflight, preflight, web_origin};
use accipiter_http::request_count::count;
use accipiter_http::responses::{document_response, finish, internal, problem_of};
use accipiter_http::{
    Activity, AllowedOrigins, BODY_LIMIT, ForwardedForHeader, HeldPlace, METADATA_PATH,
    ResourceMetadata,
};
use axum::extract::{Request, State};
use axum::http::request::Parts;
use axum::response::Response;
use serde_json::Map;

use crate::admin_models::MAXIMUM_REGISTRATION_BODY;
use crate::development_token::DevelopmentRequest;
use crate::matching::{Target, find_with};
use crate::open_functions::{OpenFunction, OpenRequest};
use crate::protected::{Door, ProtectedRequest};
use crate::request_count::is_administration;
use crate::route::{Method, Version};
use crate::served::ServedFunction;

/// What every connection of the door shares.
pub(crate) struct Shared {
    pub(crate) path: Arc<RequestPath>,
    pub(crate) query: Arc<QueryPath>,
    pub(crate) allowed_origins: AllowedOrigins,
    pub(crate) forwarded_for: Option<ForwardedForHeader>,
    pub(crate) metadata: ResourceMetadata,
    pub(crate) running: Version,
}

/// The state of one connection: what is shared, the address of the peer, and its requests
/// (API-2.12).
#[derive(Clone)]
pub(crate) struct Connection {
    pub(crate) shared: Arc<Shared>,
    pub(crate) peer: SocketAddr,
    pub(crate) activity: Arc<Activity>,
}

/// Answers one request, and counts it (OPS-5.4). Over the maximum of requests in progress, the
/// answer comes before any other work: neither the body nor the token is read (LIM-10.1).
///
/// Every response carries the `request_id`, `Cache-Control: no-store` and
/// `X-Content-Type-Options: nosniff`, and never sets a cookie. When the request identifier
/// cannot be generated, the answer is 500 without a body and without `Accipiter-Request-Id`.
pub(crate) async fn handle(State(connection): State<Connection>, request: Request) -> Response {
    let shared = connection.shared.as_ref();
    let Ok(request_id) = shared.path.start() else {
        let mut response = internal();
        finish(&mut response, None);
        count(DoorName::Api, &response);
        return response;
    };
    let (parts, body) = request.into_parts();
    let origin = web_origin(&parts.headers, &shared.allowed_origins);
    let target = find_with(
        requested_path(parts.uri.path(), &shared.metadata),
        parts.method.as_str(),
        shared.path.offers_development_tokens(),
    );
    let mut response = match shared.query.enter(kind_of(&target)) {
        Some(place) => {
            let mut response = if is_preflight(&parts.method, &parts.headers) {
                match origin {
                    WebOrigin::Allowed(_) => preflight(&http_names(&target.path_methods())),
                    WebOrigin::Absent | WebOrigin::NotAllowed => {
                        problem_of(ErrorCode::ApiOriginNotAllowed, request_id, Map::new())
                    }
                }
            } else {
                let entered = Entered {
                    request_id,
                    place: &place,
                };
                with_body(&connection, &parts, &target, body, entered).await
            };
            let held = HeldPlace(Arc::new(place));
            response.extensions_mut().insert(held);
            response
        }
        None => document_response(&QueryPath::overloaded(request_id)),
    };
    decorate(&mut response, &origin);
    finish(&mut response, Some(request_id));
    count(DoorName::Api, &response);
    response
}

/// The name of each of `methods` in an HTTP request.
fn http_names(methods: &[Method]) -> Vec<&'static str> {
    methods.iter().map(|method| method.http_name()).collect()
}

/// What a request to `target` asks, before its token is read (LIM-10.2, LIM-2.7).
fn kind_of(target: &Target) -> RequestKind {
    let Target::Route(route) = target else {
        return RequestKind::Other;
    };
    match (OpenFunction::of(*route), ServedFunction::of(*route)) {
        (Some(OpenFunction::Liveness | OpenFunction::Readiness), _) => RequestKind::Health,
        (_, Some(ServedFunction::CancelRequest)) => RequestKind::Operation,
        _ if is_administration(route.path().as_str()) => RequestKind::Operation,
        _ => RequestKind::Other,
    }
}

/// A request that has its place among those in progress.
#[derive(Clone, Copy)]
struct Entered<'a> {
    request_id: accipiter_core::RequestId,
    place: &'a RequestPlace,
}

/// The answer to a request that is not a preflight, once its body is read; a query or a
/// registration whose body passes its size limit is answered after its token (REC-2.5, REC-4.1,
/// ADM-3.1). A body not complete within [`BODY_LIMIT`] of the call, made at the end of the
/// headers, gives the request up with its connection: it is not processed (API-2.12).
async fn with_body(
    connection: &Connection,
    parts: &Parts,
    target: &Target,
    body: axum::body::Body,
    entered: Entered<'_>,
) -> Response {
    let registers = matches!(target, Target::Route(route)
        if ServedFunction::of(*route) == Some(ServedFunction::RegisterModel));
    let limit = if registers {
        MAXIMUM_REGISTRATION_BODY
    } else {
        MAXIMUM_BODY
    };
    let Ok(read) = tokio::time::timeout(BODY_LIMIT, read_body(body, limit)).await else {
        return connection.activity.abandon().await;
    };
    let request_body = match (read, target) {
        (ReadBody::Complete(bytes), _) => {
            return respond(
                connection,
                parts,
                target,
                RequestBody::Read(&bytes),
                entered,
            )
            .await;
        }
        (ReadBody::TooLarge, Target::Route(route))
            if matches!(
                ServedFunction::of(*route),
                Some(
                    ServedFunction::Query
                        | ServedFunction::RegisterModel
                        | ServedFunction::PurgeCache
                        | ServedFunction::OpenSession
                        | ServedFunction::RenewSession
                        | ServedFunction::FieldValues
                        | ServedFunction::SearchValues
                        | ServedFunction::Explain
                        | ServedFunction::CatalogElement
                        | ServedFunction::SearchCatalog
                        | ServedFunction::Combinable
                )
            ) =>
        {
            RequestBody::TooLarge
        }
        (ReadBody::TooLarge | ReadBody::Failed, _) => {
            return problem_of(ErrorCode::Internal, entered.request_id, Map::new());
        }
    };
    respond(connection, parts, target, request_body, entered).await
}

/// The path of the route table that `path` names: the path of the metadata address names the
/// metadata route (RFC 9728, section 3.1); any other path names itself.
fn requested_path<'a>(path: &'a str, metadata: &ResourceMetadata) -> &'a str {
    if path == metadata.served_path() {
        METADATA_PATH
    } else {
        path
    }
}

/// The answer to a request that is not a preflight, with its whole body, or knowing that the
/// body of a query is over the size limit.
async fn respond(
    connection: &Connection,
    parts: &Parts,
    target: &Target,
    request_body: RequestBody<'_>,
    entered: Entered<'_>,
) -> Response {
    let Entered { request_id, place } = entered;
    let shared = connection.shared.as_ref();
    let query = parts.uri.query();
    let body = request_body.bytes();
    if *target == Target::DevelopmentToken {
        let request = DevelopmentRequest {
            headers: &parts.headers,
            query,
            body,
            request_id,
        };
        return crate::development_token::answer(&shared.path, &request);
    }
    if let Target::Route(route) = target
        && let Some(function) = OpenFunction::of(*route)
    {
        let request = OpenRequest {
            route: *route,
            headers: &parts.headers,
            query,
            body,
            request_id,
            core: &shared.query,
        };
        return crate::open_functions::answer(function, &request, &shared.metadata, shared.running)
            .await;
    }
    let door = Door {
        path: &shared.path,
        query: &shared.query,
        forwarded_for: shared.forwarded_for.as_ref(),
        metadata: &shared.metadata,
        running: shared.running,
    };
    let request = ProtectedRequest {
        target,
        method: parts.method.as_str(),
        path: parts.uri.path(),
        headers: &parts.headers,
        query,
        body: request_body,
        peer: connection.peer,
        request_id,
        place,
    };
    crate::protected::answer(&door, &request).await
}
