//! The results of the protocol: what every one carries, and that of a tool (MCP-2.6, MCP-4.1,
//! MCP-4.2, MCP-6.1).

use accipiter_contracts::canonical::canonical_json;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::{ErrorClass, ErrorDocument};
use accipiter_contracts::failure::AccipiterError;
use accipiter_core::RequestId;
use accipiter_functions::error_document;
use accipiter_http::responses::json_response;
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::{Map, Value, json};

use crate::calls::Answer;
use crate::schema::with;

/// The member of the `_meta` of every result that names this server (MCP-2.6).
const SERVER_MEMBER: &str = "io.modelcontextprotocol/serverInfo";

/// The JSON-RPC message with the result of a call, and the class of its error if it failed.
#[derive(Debug, PartialEq)]
pub(crate) struct ToolMessage {
    /// The message.
    pub(crate) message: Value,
    /// The class of the error of the tool, which the request count reads (OPS-5.4).
    pub(crate) class: Option<ErrorClass>,
}

impl ToolMessage {
    /// The message as a whole response: 200, whether the tool failed or not (MCP-6.1).
    pub(crate) fn response(self) -> Response {
        let mut response = json_response(StatusCode::OK, &self.message);
        if let Some(class) = self.class {
            response.extensions_mut().insert(class);
        }
        response
    }
}

/// The message that answers the request `id` with `members`, a JSON object, and what every result
/// carries.
pub(crate) fn message(id: &Value, members: Value) -> Value {
    let mut result = match members {
        Value::Object(members) => members,
        _ => Map::new(),
    };
    let server = json!({"name": "accipiter", "version": env!("CARGO_PKG_VERSION")});
    result.insert("_meta".to_owned(), json!({ SERVER_MEMBER: server }));
    result.insert("resultType".to_owned(), json!("complete"));
    json!({"id": id, "jsonrpc": "2.0", "result": result})
}

/// The message that answers the call `id`, the request `request_id`, with what its tool answered:
/// its document as `structuredContent`, and the same one in canonical JSON as the only block of
/// `content`. The document of an error goes the same way, with `isError`.
pub(crate) fn tool_message(id: &Value, answer: Answer, request_id: RequestId) -> ToolMessage {
    let written = answer.and_then(|document| {
        written(&document, false).ok_or_else(|| {
            let error = AccipiterError::new(ErrorCode::Internal, request_id);
            error_document(error, request_id)
        })
    });
    let (members, class) = match written {
        Ok(members) => (members, None),
        Err(document) => (failure(&document), Some(document.class)),
    };
    ToolMessage {
        message: message(id, members),
        class,
    }
}

/// The members of the result of a tool that failed with `document`.
fn failure(document: &ErrorDocument) -> Value {
    let value = serde_json::to_value(document).ok();
    let members = value.and_then(|value| written(&value, true));
    members.unwrap_or_else(|| json!({"content": [], "isError": true}))
}

/// The members of a result with `document`; `None` when it has no canonical form.
fn written(document: &Value, failed: bool) -> Option<Value> {
    let text = canonical_json(document).ok()?;
    let members = json!({
        "content": [{"text": text, "type": "text"}],
        "structuredContent": document,
    });
    Some(if failed {
        with(members, "isError", json!(true))
    } else {
        members
    })
}
