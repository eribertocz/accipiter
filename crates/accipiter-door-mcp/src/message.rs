//! Reading the body of a `POST` to the door: one JSON-RPC 2.0 request or notification, and what
//! the protocol requires in its `_meta` (MCP-2.1a, checks 5 and 6 of MCP-2.2a).

use serde_json::{Map, Value};

use crate::protocol_error::ProtocolError;

/// The member of `_meta` with the version of the protocol.
const VERSION_MEMBER: &str = "io.modelcontextprotocol/protocolVersion";

/// The member of `_meta` with the capabilities of the client.
const CAPABILITIES_MEMBER: &str = "io.modelcontextprotocol/clientCapabilities";

/// One JSON-RPC message that the door takes.
#[derive(Debug, PartialEq)]
pub(crate) enum Message {
    /// A request, which has an answer.
    Request(ProtocolRequest),
    /// A notification, which the door ignores (MCP-2.1a).
    Notification,
}

/// A JSON-RPC request.
#[derive(Debug, PartialEq)]
pub(crate) struct ProtocolRequest {
    /// Its identifier, a string or a number.
    pub(crate) id: Value,
    /// Its method.
    pub(crate) method: String,
    /// Its parameters, empty when they are not an object.
    pub(crate) params: Map<String, Value>,
}

/// A body that is not a message, with the identifier read from it, `null` without one.
#[derive(Debug, PartialEq)]
pub(crate) struct NoMessage {
    pub(crate) id: Value,
    pub(crate) error: ProtocolError,
}

/// Reads `body` (check 5 of MCP-2.2a). A batch, which is an array, and a response, which has no
/// `method`, are not requests.
pub(crate) fn read(body: &[u8]) -> Result<Message, NoMessage> {
    let value: Value = serde_json::from_slice(body).map_err(|_| NoMessage {
        id: Value::Null,
        error: ProtocolError::ParseError,
    })?;
    let id = value.get("id").cloned();
    let readable = id.clone().filter(is_identifier);
    message(value, id).ok_or(NoMessage {
        id: readable.unwrap_or(Value::Null),
        error: ProtocolError::InvalidRequest,
    })
}

/// The message that `value` is, whose member `id` is `id`.
fn message(value: Value, id: Option<Value>) -> Option<Message> {
    let Value::Object(mut members) = value else {
        return None;
    };
    let Some(Value::String(method)) = members.remove("method") else {
        return None;
    };
    if members.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return None;
    }
    let params = match members.remove("params") {
        None | Some(Value::Array(_)) => Map::new(),
        Some(Value::Object(params)) => params,
        Some(_) => return None,
    };
    let Some(id) = id else {
        return Some(Message::Notification);
    };
    is_identifier(&id).then_some(Message::Request(ProtocolRequest { id, method, params }))
}

/// Whether `value` can identify a request.
fn is_identifier(value: &Value) -> bool {
    value.is_string() || value.is_number()
}

impl ProtocolRequest {
    /// The version of the protocol that `_meta` states, once it has what the protocol requires
    /// (check 6 of MCP-2.2a). `clientInfo` is optional.
    pub(crate) fn version(&self) -> Result<&str, ProtocolError> {
        let meta = self.params.get("_meta").and_then(Value::as_object);
        let member = |name: &str| meta.and_then(|meta| meta.get(name));
        let version = member(VERSION_MEMBER).and_then(Value::as_str);
        let has_capabilities = member(CAPABILITIES_MEMBER).is_some_and(Value::is_object);
        version
            .filter(|_| has_capabilities)
            .ok_or(ProtocolError::InvalidParams)
    }

    /// The name of the tool of a `tools/call`, as its body states it.
    pub(crate) fn tool_name(&self) -> Option<&str> {
        self.params.get("name").and_then(Value::as_str)
    }

    /// The context that the client names in `_meta` for the traces (MCP-2.6).
    pub(crate) fn traceparent(&self) -> Option<&str> {
        self.params.get("_meta")?.get("traceparent")?.as_str()
    }

    /// The token with which the client asks for the progress of the request, a string or a number
    /// (MCP-7.2).
    pub(crate) fn progress_token(&self) -> Option<&Value> {
        let token = self.params.get("_meta")?.get("progressToken")?;
        is_identifier(token).then_some(token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn refused(body: &str) -> (Value, i64) {
        let refused = read(body.as_bytes()).unwrap_err();
        (refused.id, refused.error.code())
    }

    #[test]
    fn mcp_2_2a_a_body_that_is_not_json_has_no_identifier() {
        for body in ["", "{", "nothing", r#"{"id":1"#] {
            assert_eq!(refused(body), (Value::Null, -32700), "{body}");
        }
    }

    #[test]
    fn mcp_2_1a_only_one_request_is_a_request() {
        let batch =
            r#"[{"jsonrpc":"2.0","id":1,"method":"a"},{"jsonrpc":"2.0","id":2,"method":"a"}]"#;
        for (body, id) in [
            (batch, Value::Null),
            ("[]", Value::Null),
            ("1", Value::Null),
            (r#"{"jsonrpc":"2.0","id":7,"result":{}}"#, json!(7)),
            (r#"{"jsonrpc":"1.0","id":"a","method":"m"}"#, json!("a")),
            (r#"{"id":7,"method":"m"}"#, json!(7)),
            (r#"{"jsonrpc":"2.0","id":7}"#, json!(7)),
            (r#"{"jsonrpc":"2.0","id":7,"method":5}"#, json!(7)),
            (
                r#"{"jsonrpc":"2.0","id":7,"method":"m","params":1}"#,
                json!(7),
            ),
            (r#"{"jsonrpc":"2.0","id":null,"method":"m"}"#, Value::Null),
            (r#"{"jsonrpc":"2.0","id":{},"method":"m"}"#, Value::Null),
            (
                r#"{"jsonrpc":"2.0","method":"m","params":"p"}"#,
                Value::Null,
            ),
        ] {
            assert_eq!(refused(body), (id, -32600), "{body}");
        }
    }

    #[test]
    fn mcp_2_1a_a_message_without_an_identifier_is_a_notification() {
        for body in [
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}"#,
            r#"{"jsonrpc":"2.0","method":"server/discover"}"#,
        ] {
            assert_eq!(read(body.as_bytes()), Ok(Message::Notification), "{body}");
        }
    }

    #[test]
    fn mcp_2_2a_a_request_states_its_version_and_the_capabilities_of_its_client() {
        let version = |meta: Value| {
            let params = json!({ "_meta": meta });
            let request = ProtocolRequest {
                id: json!(1),
                method: "m".to_owned(),
                params: params.as_object().cloned().unwrap(),
            };
            request.version().map(str::to_owned)
        };
        let complete = json!({VERSION_MEMBER: "v", CAPABILITIES_MEMBER: {}});
        assert_eq!(version(complete), Ok("v".to_owned()));
        for incomplete in [
            json!(null),
            json!([]),
            json!({}),
            json!({VERSION_MEMBER: "v"}),
            json!({CAPABILITIES_MEMBER: {}}),
            json!({VERSION_MEMBER: 1, CAPABILITIES_MEMBER: {}}),
            json!({VERSION_MEMBER: "v", CAPABILITIES_MEMBER: []}),
        ] {
            assert_eq!(version(incomplete), Err(ProtocolError::InvalidParams));
        }
    }
}
