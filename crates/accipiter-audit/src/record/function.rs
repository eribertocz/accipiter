//! The one record of a request to a function that has no start record: an end record that names
//! the function in `asked.action` (AUD-2.5, DIS-1.7a).

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use accipiter_contracts::documents::audit_record::Phase;
use accipiter_ports::{AuditError, DiscoverEnd, RequestContext, SessionEnd, Status};

use super::{outcome, pinned_value, request};

/// What the record of a function holds besides the request itself.
struct FunctionEnd<'a> {
    context: &'a RequestContext,
    /// `asked.action`: its `operationId`.
    action: &'static str,
    /// `asked.target`.
    target: Option<&'a str>,
    /// `pinned`.
    pinned: Option<Value>,
    status: &'a Status,
    timings_ms: &'a BTreeMap<String, u64>,
    warnings: &'a [String],
}

/// The record of a session route: `asked.target` is the presented session of a renewal, and
/// `session_id` and `pinned` those of the session the answer describes (AUD-2.5).
pub(super) fn session_end(end: &SessionEnd) -> Result<Map<String, Value>, AuditError> {
    function_end(FunctionEnd {
        context: &end.context,
        action: end.action,
        target: end.target.as_deref(),
        pinned: end.pinned.as_ref().map(pinned_value),
        status: &end.status,
        timings_ms: &end.timings_ms,
        warnings: &[],
    })
}

/// The record of a discover function that executes no query: `pinned` holds the pinned model
/// (DIS-1.7a).
pub(super) fn discover_end(end: &DiscoverEnd) -> Result<Map<String, Value>, AuditError> {
    let model = end.model.as_ref();
    function_end(FunctionEnd {
        context: &end.context,
        action: end.action,
        target: None,
        pinned: model.map(|model| json!({ "model": model.as_str() })),
        status: &end.status,
        timings_ms: &end.timings_ms,
        warnings: &end.warnings,
    })
}

fn function_end(end: FunctionEnd<'_>) -> Result<Map<String, Value>, AuditError> {
    let mut body = request(end.context, Phase::End)?;
    if let Some(pinned) = end.pinned {
        body.insert("pinned".to_owned(), pinned);
    }
    let mut asked = Map::new();
    asked.insert("action".to_owned(), json!(end.action));
    if let Some(target) = end.target {
        asked.insert("target".to_owned(), json!(target));
    }
    body.insert("asked".to_owned(), Value::Object(asked));
    body.insert("outcome".to_owned(), outcome(end.status, None));
    if !end.timings_ms.is_empty() {
        body.insert("timings_ms".to_owned(), json!(end.timings_ms));
    }
    if !end.warnings.is_empty() {
        body.insert("warnings".to_owned(), json!(end.warnings));
    }
    Ok(body)
}
