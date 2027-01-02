//! The `outputSchema` of each tool: the document that its function answers, with the mark of each
//! field that comes from the model or from the data (MCP-3.5, MCP-3.8, MCP-4.2, MCP-5.3).
//!
//! It describes the results without `isError`. The document of an error is beside it, in the
//! definition `error`, which no result refers to: there the fields that Menura writes have their
//! mark (MCP-5.4, MCP-6.1).

mod catalog;

use serde_json::{Value, json};

use super::parts::{array, object, of_data, of_model, text, with};
use crate::tool::Tool;

/// The schema of the answers of `tool`.
pub(crate) fn of(tool: Tool) -> Value {
    let mut schema = answer(tool);
    schema = with(schema, "$defs", json!({"error": error()}));
    schema
}

fn answer(tool: Tool) -> Value {
    match tool {
        Tool::Capabilities => capabilities(),
        Tool::OpenSession | Tool::RenewSession => session(),
        Tool::DescribeSession => object(
            &["session", "news"],
            &json!({"news": news(), "session": session()}),
        ),
        Tool::ListCatalog => catalog::page(),
        Tool::SearchCatalog => catalog::search(),
        Tool::DescribeElement => catalog::element(),
        Tool::Combinable => catalog::combinable(),
        Tool::ModelChanges => catalog::changes(),
        Tool::Freshness => freshness(),
        Tool::FieldValues => values(),
        Tool::SearchValues => value_search(),
        Tool::Query => query(),
        Tool::GetReceipt => object(&["receipt"], &json!({"receipt": text()})),
        Tool::VerifyReceipt => verdict(),
        Tool::CompareReceipts => comparison(),
    }
}

/// The members `contract` and `contract_version` of a document of the contract `name`, added to
/// `properties`.
fn of_contract(name: &str, mut properties: Value) -> Value {
    properties = with(properties, "contract", json!({"const": name}));
    properties = with(
        properties,
        "contract_version",
        json!({"pattern": r"^1\.\d+\.\d+$", "type": "string"}),
    );
    properties
}

fn instant() -> Value {
    json!({"format": "date-time", "type": "string"})
}

fn identifier() -> Value {
    json!({"format": "uuid", "type": "string"})
}

fn boolean() -> Value {
    json!({"type": "boolean"})
}

fn count() -> Value {
    json!({"minimum": 0, "type": "integer"})
}

/// `accipiter.capabilities`, as this door states it (MCP-3.8).
fn capabilities() -> Value {
    let quota = json!({"minimum": 0, "type": ["integer", "null"]});
    let usage = json!({
        "concurrent_requests": count(),
        "quota_seconds_used": quota,
        "requests_last_minute": count(),
    });
    let required = [
        "contract",
        "contract_version",
        "accipiter_version",
        "contracts",
        "menura_version",
        "doors",
        "functions",
        "lane",
        "limits",
        "result_formats",
        "business_time_zone",
        "client_time_zone_allowed",
        "max_session_seconds",
    ];
    let properties = json!({
        "accipiter_version": text(),
        "business_time_zone": text(),
        "client_time_zone_allowed": boolean(),
        "contracts": {"additionalProperties": text(), "type": "object"},
        "doors": array(&json!({"enum": ["api", "mcp", "sql"]})),
        "functions": array(&text()),
        "jobs": job_limits(),
        "lane": {"enum": ["emergency", "screen", "external", "agents", "background", "warm"]},
        "limits": {"type": "object"},
        "max_session_seconds": {"minimum": 1, "type": "integer"},
        "menura_version": text(),
        "result_formats": array(&json!({"enum": ["json"]})),
        "usage": object(
            &["requests_last_minute", "concurrent_requests", "quota_seconds_used"],
            &usage,
        ),
    });
    object(
        &required,
        &of_contract("accipiter.capabilities", properties),
    )
}

/// The limits of the jobs of the caller and what it uses of them (DIS-7.1).
fn job_limits() -> Value {
    let limit = json!({"minimum": 1, "type": "integer"});
    object(
        &[
            "max_concurrent",
            "running",
            "max_stored_bytes",
            "stored_bytes",
            "result_ttl_seconds",
            "max_stored_bytes_total",
        ],
        &json!({
            "max_concurrent": limit,
            "max_stored_bytes": limit,
            "max_stored_bytes_total": limit,
            "result_ttl_seconds": limit,
            "running": count(),
            "stored_bytes": count(),
        }),
    )
}

/// What changed since a session was opened (SES-5.2).
fn changed() -> Value {
    json!({"items": {"enum": ["data", "model"]}, "type": "array", "uniqueItems": true})
}

/// `accipiter.session`.
fn session() -> Value {
    let required = [
        "contract",
        "contract_version",
        "session_id",
        "kind",
        "model",
        "manifest_id",
        "published_at",
        "reference_time",
        "time_zone",
        "expires_at",
        "expiry_shortened",
        "has_live_tables",
    ];
    let properties = json!({
        "changed": changed(),
        "expires_at": instant(),
        "expiry_shortened": boolean(),
        "has_live_tables": boolean(),
        "kind": {"enum": ["current", "past"]},
        "manifest_id": of_data(text()),
        "model": of_model(text()),
        "published_at": instant(),
        "reference_time": instant(),
        "session_id": identifier(),
        "ticket": text(),
        "time_zone": text(),
    });
    object(&required, &of_contract("accipiter.session", properties))
}

/// The news of a session (SES-5.2).
fn news() -> Value {
    let properties = json!({"changed": changed(), "session_id": identifier(), "usable": boolean()});
    object(&["session_id", "changed", "usable"], &properties)
}

/// The freshness of the datasets (DIS-6.1a).
fn freshness() -> Value {
    let publication = json!({
        "properties": {"manifest_id": of_data(text()), "published_at": instant()},
        "required": ["manifest_id", "published_at"],
        "type": ["object", "null"],
    });
    let seconds = || json!({"type": ["integer", "null"]});
    let dataset = json!({
        "age_seconds": seconds(),
        "data_as_of": of_data(json!({"type": ["string", "null"]})),
        "dataset": of_model(text()),
        "meets_target": {"type": ["boolean", "null"]},
        "status": {"enum": ["healthy", "stale", "degraded", "unknown"]},
        "target_seconds": seconds(),
    });
    let required = [
        "dataset",
        "data_as_of",
        "target_seconds",
        "age_seconds",
        "meets_target",
        "status",
    ];
    let datasets = array(&object(&required, &dataset));
    object(
        &["publication", "datasets"],
        &json!({"datasets": datasets, "publication": publication}),
    )
}

/// The columns of a result, whose names and types come from the model (`contracts/result.md`).
fn columns() -> Value {
    let properties = json!({"name": text(), "nullable": boolean(), "type": text()});
    // The parameters of a type keep the names of Menura.
    let column = with(
        object(&["name", "type"], &properties),
        "additionalProperties",
        json!({}),
    );
    array(&of_model(column))
}

/// `accipiter.result`, with the values of a field (DIS-5.3a).
fn values() -> Value {
    let required = [
        "contract",
        "contract_version",
        "request_id",
        "columns",
        "rows",
        "receipt",
        "may_have_more",
    ];
    let properties = json!({
        "columns": columns(),
        "may_have_more": boolean(),
        "receipt": text(),
        "request_id": identifier(),
        "rows": of_data(array(&json!({"type": "array"}))),
    });
    object(&required, &of_contract("accipiter.result", properties))
}

/// Where a value appears (DIS-9.4a).
fn value_search() -> Value {
    let properties = json!({
        "dataset": of_model(text()),
        "field": of_model(text()),
        "request_id": identifier(),
        "value": of_data(json!({"type": "string"})),
    });
    let found = object(&["field", "dataset", "value", "request_id"], &properties);
    object(
        &["matches", "may_have_more", "excluded_fields"],
        &json!({
            "excluded_fields": array(&of_model(text())),
            "matches": array(&found),
            "may_have_more": boolean(),
        }),
    )
}

/// The result of `query`: its rows, or none of a result over the limits (MCP-4.3, MCP-4.4).
fn query() -> Value {
    let rows = json!({"items": {"type": "array"}, "type": ["array", "null"]});
    let required = [
        "request_id",
        "inline",
        "row_count",
        "columns",
        "rows",
        "receipt",
        "result_ref",
    ];
    let properties = json!({
        "columns": columns(),
        "inline": boolean(),
        "receipt": text(),
        "request_id": identifier(),
        "result_ref": {"type": "null"},
        "row_count": count(),
        "rows": of_data(rows),
    });
    object(&required, &properties)
}

/// What a verification found (RCP-6.2a).
fn verdict() -> Value {
    let key = json!({
        "properties": {"in_force": boolean(), "kid": text()},
        "required": ["kid", "in_force"],
        "type": ["object", "null"],
    });
    let properties = json!({
        "key": key,
        "notices": {"items": text(), "type": ["array", "null"]},
        "reason": {"type": ["string", "null"]},
        "receipt_id": {"type": ["string", "null"]},
        "trustworthy": {"type": ["boolean", "null"]},
        "valid": boolean(),
    });
    let required = [
        "valid",
        "reason",
        "receipt_id",
        "key",
        "trustworthy",
        "notices",
    ];
    object(&required, &properties)
}

/// In what two requests differ, as told to a caller that is not an auditor (RCP-6.7a, MCP-3.8).
fn comparison() -> Value {
    let differences = [
        "query",
        "model",
        "reference_time",
        "time_zone",
        "data",
        "engine",
        "permissions",
    ];
    let properties = json!({
        "differences": array(&json!({"enum": differences})),
        "first": text(),
        "permissions_detail": {"type": "null"},
        "same_result": {"type": ["boolean", "null"]},
        "second": text(),
    });
    let required = [
        "first",
        "second",
        "same_result",
        "differences",
        "permissions_detail",
    ];
    object(&required, &properties)
}

/// `accipiter.error`, whose message and diagnostics may be those of Menura (MCP-5.4, REC-6.4).
fn error() -> Value {
    let diagnostic = json!({
        "code": text(),
        "location": of_model(json!({"type": "string"})),
        "message": of_model(text()),
    });
    let required = [
        "contract",
        "contract_version",
        "code",
        "class",
        "source",
        "message",
        "request_id",
    ];
    let properties = json!({
        "class": text(),
        "code": text(),
        "diagnostics": array(&object(&["code", "message"], &diagnostic)),
        "location": {"type": "string"},
        "message": of_model(text()),
        "request_id": identifier(),
        "retry_after_seconds": count(),
        "source": {"enum": ["accipiter", "menura"]},
    });
    object(&required, &of_contract("accipiter.error", properties))
}
