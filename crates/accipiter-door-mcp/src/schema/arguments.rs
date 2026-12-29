//! The `inputSchema` of each tool: the members that its function of the API door takes in its body
//! and in its query string, but for the table "Differences" of `mcp-tools.md` (MCP-3.5, MCP-3.7,
//! MCP-3.8).

use serde_json::{Map, Value, json};

use super::parts::{text, with};
use crate::tool::Tool;

/// The most metrics of one request of what can be combined (DIS-3.2a).
const MOST_METRICS: usize = 50;

/// The schema of the arguments of `tool`. No other argument is admitted.
pub(crate) fn of(tool: Tool) -> Value {
    let (required, properties) = members(tool);
    let mut properties = match properties {
        Value::Object(properties) => properties,
        _ => Map::new(),
    };
    if reads_ticket(tool) {
        properties.insert("session".to_owned(), text());
    }
    let mut schema = json!({
        "additionalProperties": false,
        "properties": properties,
        "type": "object",
    });
    if !required.is_empty() {
        schema = with(schema, "required", json!(required));
    }
    schema
}

/// The arguments of `tool` but its ticket, with the names of those it requires.
fn members(tool: Tool) -> (&'static [&'static str], Value) {
    let instant = || json!({"format": "date-time", "type": "string"});
    let count = || json!({"minimum": 1, "type": "integer"});
    match tool {
        Tool::OpenSession => (
            &[],
            json!({
                "at": instant(),
                "duration_seconds": count(),
                "manifest_id": text(),
                "reference_time": instant(),
                "time_zone": text(),
            }),
        ),
        Tool::DescribeSession => (&["session"], json!({})),
        Tool::RenewSession => (&["session"], json!({"reference_time": instant()})),
        Tool::Query => (
            &[],
            json!({
                "query": {"type": "object"},
                "reference_time": instant(),
                "sql": text(),
                "time_zone": text(),
            }),
        ),
        Tool::GetReceipt => (&["request_id"], json!({"request_id": text()})),
        Tool::VerifyReceipt => (&["receipt"], json!({"receipt": {"type": "string"}})),
        Tool::CompareReceipts => (
            &["first", "second"],
            json!({"first": {"type": "string"}, "second": {"type": "string"}}),
        ),
        _ => discovery_members(tool),
    }
}

/// As [`members`], for a function of discovery.
fn discovery_members(tool: Tool) -> (&'static [&'static str], Value) {
    let count = || json!({"minimum": 1, "type": "integer"});
    match tool {
        Tool::ListCatalog => (
            &[],
            json!({
                "cursor": {"type": "string"},
                "known_version": text(),
                "limit": count(),
                "view": {"enum": ["full", "list"]},
            }),
        ),
        Tool::SearchCatalog => (
            &["text"],
            json!({"cursor": text(), "limit": count(), "text": text()}),
        ),
        Tool::DescribeElement => (
            &["kind", "reference"],
            json!({"kind": {"enum": ["dataset", "field", "metric"]}, "reference": text()}),
        ),
        Tool::Combinable => (
            &["metrics"],
            json!({"metrics": {
                "items": text(),
                "maxItems": MOST_METRICS,
                "minItems": 1,
                "type": "array",
                "uniqueItems": true,
            }}),
        ),
        Tool::FieldValues => (
            &["field"],
            json!({
                "contains": {"maxLength": 200, "minLength": 1, "type": "string"},
                "field": text(),
                "filter": text(),
                "limit": count(),
            }),
        ),
        Tool::SearchValues => (
            &["text"],
            json!({"text": {"minLength": 2, "type": "string"}}),
        ),
        _ => (&[], json!({})),
    }
}

/// Whether the function of `tool` reads a session ticket (MCP-3.7).
const fn reads_ticket(tool: Tool) -> bool {
    !matches!(
        tool,
        Tool::OpenSession
            | Tool::ModelChanges
            | Tool::GetReceipt
            | Tool::VerifyReceipt
            | Tool::CompareReceipts
    )
}
