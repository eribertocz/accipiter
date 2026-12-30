//! The checks of MCP-2.2a from the token on, in their order, with the record of each rejection
//! (MCP-2.2b).

use std::net::SocketAddr;
use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_core::{AuthenticationFailure, Identity, Received};
use accipiter_http::identity_responses::authentication_failure;
use accipiter_http::media::{BodyKind, body_kind, is_acceptable};
use accipiter_http::network_origin;
use accipiter_http::presented::{BoundRequest, presented_token};
use accipiter_http::responses::{bare, method_not_allowed, problem_of};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::Response;
use serde_json::{Map, Value};

use crate::calls::{self, Asked};
use crate::handler::{Arrival, LimitedBody, Path, Shared, has_query};
use crate::headers;
use crate::message::{self, Message, ProtocolRequest};
use crate::methods::{Method, discovered, listed_tools};
use crate::protocol_error::{PROTOCOL_VERSION, ProtocolError};
use crate::tool::Tool;

/// A request that is not a preflight nor asks for the metadata, with its body.
pub(crate) struct Presented<'a> {
    pub(crate) parts: &'a Parts,
    pub(crate) path: Path,
    pub(crate) body: LimitedBody,
    pub(crate) peer: SocketAddr,
    pub(crate) arrival: Arrival<'a>,
}

/// A rejection by a check after the token.
enum Rejection {
    /// Checks 3 and 4: the document of ERR-3.1.
    Document(ErrorCode),
    /// Checks 5 to 10: a JSON-RPC error, for the request of this identifier.
    Protocol(Value, ProtocolError),
}

/// A request that passed the checks 3 to 10.
enum Passed {
    /// What has its answer already.
    Answered(Response),
    /// The call of a tool.
    Call(Tool, ProtocolRequest),
}

/// The answer to `request` (MCP-2.2a). A rejection by the checks 2 to 10 leaves its one record, with
/// its exact code, the purpose `discover` and no action (MCP-2.2b).
pub(crate) async fn answer(shared: &Arc<Shared>, request: &Presented<'_>) -> Response {
    let Arrival {
        request_id,
        place,
        count,
        arrived,
        ..
    } = request.arrival;
    let received = shared
        .path
        .received(request_id, Door::Mcp, Purpose::Discover);
    let identity = match identify(shared, request, &received).await {
        Ok(identity) => identity,
        Err(failure) => {
            // Without `scope`, because the body was not interpreted yet (MCP-6.3).
            let address = shared.metadata.address();
            return authentication_failure(failure, request_id, &[], address);
        }
    };
    count.in_lane(identity.lane.clone());
    match passed(shared, request, &identity) {
        Ok(Passed::Answered(response)) => response,
        Ok(Passed::Call(tool, message)) => {
            let asked = Asked {
                shared,
                tool,
                message,
                headers: &request.parts.headers,
                received: &received,
                identity: &identity,
                place,
                arrived,
            };
            calls::answer(asked).await
        }
        Err(rejection) => {
            let code = rejection.recorded_code();
            shared.path.record_refused(&received, &identity, code).await;
            rejection.response(request)
        }
    }
}

/// Check 2: the brake, the place of the token and the token, as in the API door (MCP-2.4).
async fn identify(
    shared: &Shared,
    request: &Presented<'_>,
    received: &Received,
) -> Result<Identity, AuthenticationFailure> {
    let Presented { parts, .. } = request;
    let origin = network_origin(&parts.headers, shared.forwarded_for.as_ref(), request.peer);
    let bound = BoundRequest {
        method: parts.method.as_str(),
        uri: format!("{}{}", shared.metadata.origin(), parts.uri.path()),
    };
    let body = request.body.bytes();
    let token = presented_token(&parts.headers, parts.uri.query(), body, bound);
    shared.path.identify(received, origin, token).await
}

/// What `request` of `identity` is when it passes the checks 3 to 10, or the first one that fails.
fn passed(
    shared: &Shared,
    request: &Presented<'_>,
    identity: &Identity,
) -> Result<Passed, Rejection> {
    let body = delivered(request).map_err(Rejection::Document)?;
    let message =
        message::read(body).map_err(|refused| Rejection::Protocol(refused.id, refused.error))?;
    match message {
        Message::Notification => Ok(Passed::Answered(bare(StatusCode::ACCEPTED))),
        Message::Request(asked) => {
            if let Some(traceparent) = asked.traceparent() {
                request.arrival.span.has_parent(traceparent);
            }
            let id = asked.id.clone();
            run(shared, request.parts, identity, asked)
                .map_err(|error| Rejection::Protocol(id, error))
        }
    }
}

/// Checks 3 and 4: the path, the method, no query string, the media type and the size.
fn delivered<'a>(request: &'a Presented<'_>) -> Result<&'a [u8], ErrorCode> {
    let Presented { parts, path, .. } = request;
    if *path == Path::Unknown {
        return Err(ErrorCode::ApiNotFound);
    }
    if *path != Path::Mcp || !path.methods().contains(&parts.method.as_str()) {
        return Err(ErrorCode::ApiMethodNotAllowed);
    }
    if has_query(parts) {
        return Err(ErrorCode::ApiUnknownParameter);
    }
    match &request.body {
        LimitedBody::TooLarge if body_kind(&parts.headers) == BodyKind::Json => {
            Err(ErrorCode::RecRequestTooLarge)
        }
        LimitedBody::Read(body) if is_acceptable(&parts.headers, body) => Ok(body),
        LimitedBody::Read(_) | LimitedBody::TooLarge => Err(ErrorCode::ApiUnsupportedMediaType),
    }
}

/// Checks 6 to 10, and the result of a method that has no more.
fn run(
    shared: &Shared,
    parts: &Parts,
    identity: &Identity,
    asked: ProtocolRequest,
) -> Result<Passed, ProtocolError> {
    let version = asked.version()?;
    headers::check(&parts.headers, &asked, version)?;
    if version != PROTOCOL_VERSION {
        return Err(ProtocolError::UnsupportedVersion {
            requested: version.to_owned(),
        });
    }
    match Method::of(&asked.method).ok_or(ProtocolError::MethodNotFound)? {
        Method::Discover => Ok(Passed::Answered(discovered(&asked.id, shared.tools_ttl))),
        // The list has no pages (MCP-3.4).
        Method::ListTools if asked.params.contains_key("cursor") => {
            Err(ProtocolError::InvalidParams)
        }
        Method::ListTools => {
            let tools = Tool::of(identity);
            Ok(Passed::Answered(listed_tools(
                &asked.id,
                tools,
                shared.tools_ttl,
            )))
        }
        Method::CallTool => {
            let tool = asked.tool_name().and_then(Tool::named);
            let tool = tool.ok_or(ProtocolError::InvalidParams)?;
            Ok(Passed::Call(tool, asked))
        }
    }
}

impl Rejection {
    /// The code in the record of the rejection (AUD-2.2).
    const fn recorded_code(&self) -> &'static str {
        match self {
            Self::Document(code) => code.text(),
            Self::Protocol(_, error) => error.recorded_code(),
        }
    }

    /// The answer to `request`.
    fn response(&self, request: &Presented<'_>) -> Response {
        match self {
            Self::Document(ErrorCode::ApiMethodNotAllowed) => {
                method_not_allowed(request.path.methods(), request.arrival.request_id)
            }
            Self::Document(code) => problem_of(*code, request.arrival.request_id, Map::new()),
            Self::Protocol(id, error) => error.response(id),
        }
    }
}
