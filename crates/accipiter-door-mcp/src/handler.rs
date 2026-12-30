//! The one handler of the door: every request, from its identifier to its response, with what
//! comes before its token (MCP-2.1, MCP-2.4a, MCP-2.5, check 1 of MCP-2.2a).

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door;
use accipiter_core::{
    MonotonicInstant, QueryPath, RequestId, RequestKind, RequestPath, RequestPlace,
};
use accipiter_http::body::{MAXIMUM_BODY, ReadBody, receive_body};
use accipiter_http::cors::{WebOrigin, decorate, is_preflight, preflight_with, web_origin};
use accipiter_http::media::is_acceptable;
use accipiter_http::request_count::RequestCount;
use accipiter_http::responses::{document_response, finish, internal, problem_of, with_body};
use accipiter_http::{
    Activity, AllowedOrigins, ForwardedForHeader, HeldPlace, METADATA_PATH, RequestSpan,
    ResourceMetadata,
};
use axum::extract::{Request, State};
use axum::http::request::Parts;
use axum::http::{Method as HttpMethod, StatusCode};
use axum::response::Response;
use serde_json::Map;

use crate::address::MCP_PATH;
use crate::checks::{self, Presented};
use crate::headers::PROTOCOL_HEADERS;
use crate::settings::InlineLimits;

/// What every connection of the door shares.
pub(crate) struct Shared {
    pub(crate) identity: Arc<RequestPath>,
    pub(crate) path: Arc<QueryPath>,
    pub(crate) allowed_origins: AllowedOrigins,
    pub(crate) forwarded_for: Option<ForwardedForHeader>,
    pub(crate) metadata: ResourceMetadata,
    pub(crate) tools_ttl: Duration,
    pub(crate) inline: InlineLimits,
}

/// The state of one connection: what is shared, the address of the peer, and its requests
/// (API-2.12).
#[derive(Clone)]
pub(crate) struct Connection {
    pub(crate) shared: Arc<Shared>,
    pub(crate) peer: SocketAddr,
    pub(crate) activity: Arc<Activity>,
}

/// Answers one request, and counts it (OPS-5.4). Over the maximum of requests in progress, which
/// the doors share, the answer comes before any other work (LIM-10.1, MCP-2.2a).
///
/// Every response carries the headers of the API door (MCP-2.1, API-1.3, API-2.7).
pub(crate) async fn handle(State(connection): State<Connection>, request: Request) -> Response {
    let shared = connection.shared.as_ref();
    let count = RequestCount::new(Door::Mcp);
    let Ok(request_id) = shared.identity.start() else {
        let mut response = internal();
        finish(&mut response, None);
        count.answered(&mut response);
        return response;
    };
    let span = RequestSpan::new(Door::Mcp, request_id, request.headers());
    let answered = entered(&connection, request, request_id, &count, &span);
    let mut response = span.around(answered).await;
    count.answered(&mut response);
    response
}

/// The answer to `request`, whose identifier is `request_id`, with the headers that every one has.
async fn entered(
    connection: &Connection,
    request: Request,
    request_id: RequestId,
    count: &RequestCount,
    span: &RequestSpan,
) -> Response {
    let shared = connection.shared.as_ref();
    let origin = web_origin(request.headers(), &shared.allowed_origins);
    let mut response = match shared.path.enter(RequestKind::Other) {
        Some(place) => {
            let arrival = Arrival {
                request_id,
                place: &place,
                count,
                span,
                arrived: shared.path.clock().now_monotonic(),
            };
            let mut response = answer(connection, request, &origin, arrival).await;
            let held = HeldPlace(Arc::new(place));
            response.extensions_mut().insert(held);
            response
        }
        None => document_response(&QueryPath::overloaded(request_id)),
    };
    decorate(&mut response, &origin);
    finish(&mut response, Some(request_id));
    response
}

/// A request that has its place among those in progress.
#[derive(Clone, Copy)]
pub(crate) struct Arrival<'a> {
    pub(crate) request_id: RequestId,
    pub(crate) place: &'a RequestPlace,
    /// Its count (OPS-5.4).
    pub(crate) count: &'a RequestCount,
    /// Its span (REC-3.3).
    pub(crate) span: &'a RequestSpan,
    /// The reading of the monotonic clock when it arrived.
    pub(crate) arrived: MonotonicInstant,
}

/// The path of a request, as the door knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Path {
    /// `/mcp`.
    Mcp,
    /// Either address of the metadata (MCP-2.4a).
    Metadata,
    /// Any other one.
    Unknown,
}

impl Path {
    /// The path `path` of a door whose metadata is `metadata`.
    fn of(path: &str, metadata: &ResourceMetadata) -> Self {
        if path == MCP_PATH {
            Self::Mcp
        } else if path == METADATA_PATH || path == metadata.served_path() {
            Self::Metadata
        } else {
            Self::Unknown
        }
    }

    /// The methods the path answers, by their HTTP names.
    pub(crate) const fn methods(self) -> &'static [&'static str] {
        match self {
            Self::Mcp => &["POST"],
            Self::Metadata => &["GET"],
            Self::Unknown => &[],
        }
    }
}

/// The answer to a request that has its place: the check of its origin, a preflight, and the
/// rest once its body is read. A body that is late or cannot be read has no answer (API-2.12).
async fn answer(
    connection: &Connection,
    request: Request,
    origin: &WebOrigin,
    arrival: Arrival<'_>,
) -> Response {
    let shared = &connection.shared;
    let request_id = arrival.request_id;
    if *origin == WebOrigin::NotAllowed {
        return problem_of(ErrorCode::McpOriginNotAllowed, request_id, Map::new());
    }
    let (parts, body) = request.into_parts();
    let path = Path::of(parts.uri.path(), &shared.metadata);
    if is_preflight(&parts.method, &parts.headers) {
        return preflight_with(path.methods(), &PROTOCOL_HEADERS);
    }
    let activity = connection.activity.as_ref();
    let read = match receive_body(activity, parts.version, body, MAXIMUM_BODY).await {
        ReadBody::Complete(bytes) => LimitedBody::Read(bytes),
        ReadBody::TooLarge => LimitedBody::TooLarge,
    };
    arrival.count.processed();
    if path == Path::Metadata && parts.method == HttpMethod::GET {
        return metadata(shared, &parts, &read, request_id);
    }
    let presented = Presented {
        parts: &parts,
        path,
        body: read,
        peer: connection.peer,
        arrival,
    };
    checks::answer(shared, &presented).await
}

/// The body of a request, within its limit.
pub(crate) enum LimitedBody {
    /// The whole body.
    Read(Vec<u8>),
    /// It passed the limit of REC-2.5.
    TooLarge,
}

impl LimitedBody {
    /// What was read of the body, nothing when it is too large.
    pub(crate) fn bytes(&self) -> &[u8] {
        match self {
            Self::Read(bytes) => bytes,
            Self::TooLarge => &[],
        }
    }
}

/// The metadata of the door, without reading any token (MCP-2.4a, IDN-1.1), with the checks of a
/// function of the API door that requires none (API-2.5, API-2.8).
fn metadata(shared: &Shared, parts: &Parts, body: &LimitedBody, request_id: RequestId) -> Response {
    let refused = |code| problem_of(code, request_id, Map::new());
    if !is_acceptable(&parts.headers, body.bytes()) {
        return refused(ErrorCode::ApiUnsupportedMediaType);
    }
    if matches!(body, LimitedBody::TooLarge) {
        return refused(ErrorCode::RecRequestTooLarge);
    }
    if has_query(parts) {
        return refused(ErrorCode::ApiUnknownParameter);
    }
    let document = shared.metadata.document().to_vec();
    with_body(StatusCode::OK, "application/json", document)
}

/// Whether a request has a query string, which the door never takes (check 3 of MCP-2.2a).
pub(crate) fn has_query(parts: &Parts) -> bool {
    parts.uri.query().is_some_and(|query| !query.is_empty())
}
