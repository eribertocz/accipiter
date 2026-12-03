//! The one handler of the door: every request, from its identifier to its response
//! (API-1.1, API-1.3).

use std::net::SocketAddr;
use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_core::RequestPath;
use axum::body::to_bytes;
use axum::extract::{Request, State};
use axum::http::request::Parts;
use axum::response::Response;
use serde_json::Map;

use crate::cors::{WebOrigin, decorate, is_preflight, preflight, web_origin};
use crate::development_token::DevelopmentRequest;
use crate::matching::{Target, find_with};
use crate::open_functions::{OpenFunction, OpenRequest};
use crate::protected::{Door, ProtectedRequest};
use crate::responses::{finish, internal, problem_of};
use crate::route::Version;
use crate::settings::{AllowedOrigins, ForwardedForHeader, METADATA_PATH, ResourceMetadata};

/// The largest request body the door reads, in bytes.
const MAXIMUM_BODY: usize = 1024 * 1024;

/// What every connection of the door shares.
pub(crate) struct Shared {
    pub(crate) path: Arc<RequestPath>,
    pub(crate) allowed_origins: AllowedOrigins,
    pub(crate) forwarded_for: Option<ForwardedForHeader>,
    pub(crate) metadata: ResourceMetadata,
    pub(crate) running: Version,
}

/// The state of one connection: what is shared and the address of the peer.
#[derive(Clone)]
pub(crate) struct Connection {
    pub(crate) shared: Arc<Shared>,
    pub(crate) peer: SocketAddr,
}

/// Answers one request, and counts it (OPS-5.4).
///
/// Every response carries the `request_id`, `Cache-Control: no-store` and
/// `X-Content-Type-Options: nosniff`, and never sets a cookie. When the request identifier
/// cannot be generated, the answer is 500 without a body and without `Accipiter-Request-Id`.
pub(crate) async fn handle(State(connection): State<Connection>, request: Request) -> Response {
    let shared = connection.shared.as_ref();
    let Ok(request_id) = shared.path.start() else {
        let mut response = internal();
        finish(&mut response, None);
        crate::request_count::count(&response);
        return response;
    };
    let (parts, body) = request.into_parts();
    let origin = web_origin(&parts.headers, &shared.allowed_origins);
    let target = find_with(
        requested_path(parts.uri.path(), &shared.metadata),
        parts.method.as_str(),
        shared.path.offers_development_tokens(),
    );
    let mut response = if is_preflight(&parts.method, &parts.headers) {
        match origin {
            WebOrigin::Allowed(_) => preflight(&target.path_methods()),
            WebOrigin::Absent | WebOrigin::NotAllowed => {
                problem_of(ErrorCode::ApiOriginNotAllowed, request_id, Map::new())
            }
        }
    } else {
        match to_bytes(body, MAXIMUM_BODY).await {
            Ok(body) => respond(&connection, &parts, &target, &body, request_id),
            Err(_) => problem_of(ErrorCode::Internal, request_id, Map::new()),
        }
    };
    decorate(&mut response, &origin);
    finish(&mut response, Some(request_id));
    crate::request_count::count(&response);
    response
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

/// The answer to a request that is not a preflight, with its whole body.
fn respond(
    connection: &Connection,
    parts: &Parts,
    target: &Target,
    body: &[u8],
    request_id: accipiter_core::RequestId,
) -> Response {
    let shared = connection.shared.as_ref();
    let query = parts.uri.query();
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
        };
        return crate::open_functions::answer(function, &request, &shared.metadata, shared.running);
    }
    let door = Door {
        path: &shared.path,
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
        body,
        peer: connection.peer,
        request_id,
    };
    crate::protected::answer(&door, &request)
}
