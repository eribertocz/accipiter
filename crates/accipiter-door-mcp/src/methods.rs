//! The methods of the protocol that the door knows, and the results of those without a tool
//! (MCP-2.3, MCP-4.1).

use std::time::Duration;

use accipiter_http::responses::json_response;
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Map, Value, json};

use crate::protocol_error::PROTOCOL_VERSION;

/// The member of the `_meta` of every result that names this server (MCP-2.6).
const SERVER_MEMBER: &str = "io.modelcontextprotocol/serverInfo";

/// A method of the protocol that the door knows (check 9 of MCP-2.2a).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Method {
    /// `server/discover` (MCP-2.3).
    Discover,
    /// `tools/list` (MCP-3.4).
    ListTools,
    /// `tools/call`.
    CallTool,
}

impl Method {
    /// The method of the name `name`, compared exactly.
    pub(crate) fn of(name: &str) -> Option<Self> {
        match name {
            "server/discover" => Some(Self::Discover),
            "tools/list" => Some(Self::ListTools),
            "tools/call" => Some(Self::CallTool),
            _ => None,
        }
    }
}

/// The answer to the `server/discover` of identifier `id`: one version, and tools as the only
/// capability (MCP-2.3). A client may keep it for `keep`.
pub(crate) fn discovered(id: &Value, keep: Duration) -> Response {
    result(
        id,
        json!({
            "cacheScope": "public",
            "capabilities": {"tools": {"listChanged": false}},
            "supportedVersions": [PROTOCOL_VERSION],
            "ttlMs": milliseconds(keep),
        }),
    )
}

/// The answer to the `tools/list` of identifier `id`: the door has no tool yet. The list depends
/// on the token, so only its client may keep it, for `keep` (MCP-3.4).
pub(crate) fn listed_tools(id: &Value, keep: Duration) -> Response {
    result(
        id,
        json!({"cacheScope": "private", "tools": [], "ttlMs": milliseconds(keep)}),
    )
}

/// `keep` in milliseconds.
fn milliseconds(keep: Duration) -> u64 {
    u64::try_from(keep.as_millis()).unwrap_or(u64::MAX)
}

/// The answer to the request `id` with `members`, a JSON object, and what every result carries
/// (MCP-2.6, MCP-4.1).
fn result(id: &Value, members: Value) -> Response {
    let mut result = match members {
        Value::Object(members) => members,
        _ => Map::new(),
    };
    let server = json!({"name": "accipiter", "version": env!("CARGO_PKG_VERSION")});
    result.insert("_meta".to_owned(), json!({ SERVER_MEMBER: server }));
    result.insert("resultType".to_owned(), json!("complete"));
    let body = json!({"id": id, "jsonrpc": "2.0", "result": result});
    json_response(StatusCode::OK, &body)
}
