//! The answers of the functions over the catalog (`contracts/catalog.md`, DIS-3, DIS-4, DIS-8.2).
//! Every text of an element comes from the model, so any member that is not declared here has the
//! same mark.

use serde_json::{Value, json};

use super::super::parts::{array, object, of_model, text, with};
use super::{boolean, of_contract};

/// The most ambiguous paths of one answer (DIS-3.2).
const MOST_PATHS: usize = 100;

/// The version of a catalog.
fn version() -> Value {
    json!({"pattern": "^acc-cat1:[0-9a-f]{64}$", "type": "string"})
}

/// The kind of an element.
fn kind() -> Value {
    json!({"enum": ["dataset", "field", "metric"]})
}

/// `properties` with the members of every answer in a language: the catalog, the model and the
/// language of its texts.
fn described(mut properties: Value) -> Value {
    properties = with(properties, "catalog_version", version());
    properties = with(properties, "language", text());
    properties = with(properties, "model", of_model(text()));
    properties
}

/// An element of the model that has always the members `required`: those that every element has,
/// and its own ones, `properties`.
fn element_of(required: &[&str], mut properties: Value) -> Value {
    let context = json!({"trust": text(), "value": of_model(json!({}))});
    let words = || of_model(json!({"type": "string"}));
    properties = with(
        properties,
        "ai_context",
        object(&["value", "trust"], &context),
    );
    properties = with(properties, "business", of_model(json!({"type": "object"})));
    properties = with(properties, "description", words());
    properties = with(properties, "id", of_model(text()));
    properties = with(properties, "label", words());
    properties = with(properties, "language", text());
    properties = with(properties, "reference", of_model(text()));
    let mut element = object(required, &properties);
    element = with(element, "additionalProperties", of_model(json!({})));
    element
}

/// The logical type of a field or a metric.
fn logical_type() -> Value {
    let logical = object(&["kind"], &json!({"kind": text()}));
    of_model(with(logical, "additionalProperties", json!({})))
}

fn dataset() -> Value {
    let field = json!({
        "grains": array(&text()),
        "is_time": boolean(),
        "personal": boolean(),
        "type": logical_type(),
    });
    let field = element_of(&["reference", "type"], field);
    element_of(&["reference"], json!({"fields": array(&field)}))
}

fn metric() -> Value {
    let properties = json!({
        "kind": {"enum": ["base", "derived", "context"]},
        "personal": boolean(),
        "reachable_datasets": array(&of_model(text())),
        "type": logical_type(),
    });
    element_of(&["reference"], properties)
}

/// `accipiter.catalog`, or that the version the client has is the current one (MCP-3.8).
pub(super) fn page() -> Value {
    let required = [
        "contract",
        "contract_version",
        "catalog_version",
        "model",
        "language",
        "datasets",
        "metrics",
    ];
    let properties = described(json!({
        "datasets": array(&dataset()),
        "metrics": array(&metric()),
        "next_cursor": text(),
        "unchanged": {"const": true},
    }));
    let mut page = object(
        &["catalog_version"],
        &of_contract("accipiter.catalog", properties),
    );
    page = with(
        page,
        "anyOf",
        json!([{"required": required}, {"required": ["unchanged"]}]),
    );
    page
}

/// The elements found (DIS-4.5a).
pub(super) fn search() -> Value {
    let found = json!({
        "description": of_model(json!({"type": "string"})),
        "id": of_model(text()),
        "kind": kind(),
        "label": of_model(json!({"type": "string"})),
        "matched_in": {"enum": ["name", "synonym", "description", "ai_context"]},
        "reference": of_model(text()),
    });
    let found = object(&["kind", "reference", "matched_in"], &found);
    let properties = json!({"matches": array(&found), "next_cursor": text()});
    object(
        &["catalog_version", "model", "language", "matches"],
        &described(properties),
    )
}

/// One element (DIS-3.1a).
pub(super) fn element() -> Value {
    let element = json!({
        "fields": array(&element_of(&["reference", "type"], json!({"type": logical_type()}))),
        "type": logical_type(),
    });
    let properties = json!({"element": element_of(&["reference"], element), "kind": kind()});
    object(
        &["catalog_version", "model", "language", "kind", "element"],
        &described(properties),
    )
}

/// What can be asked together (DIS-3.2a).
pub(super) fn combinable() -> Value {
    let path = json!({
        "from": of_model(text()),
        "paths": array(&array(&of_model(text()))),
        "to": of_model(text()),
    });
    let mut paths = array(&object(&["from", "to", "paths"], &path));
    paths = with(paths, "maxItems", json!(MOST_PATHS));
    let properties = json!({
        "ambiguous_paths": paths,
        "datasets": array(&dataset()),
        "more_ambiguous_paths": boolean(),
    });
    let required = [
        "catalog_version",
        "model",
        "language",
        "datasets",
        "ambiguous_paths",
        "more_ambiguous_paths",
    ];
    object(&required, &described(properties))
}

/// What the active model changed (DIS-8.3a).
pub(super) fn changes() -> Value {
    let change = json!({
        "change": {"enum": ["added", "removed", "changed", "renamed"]},
        "kind": kind(),
        "previous_reference": of_model(text()),
        "reference": of_model(text()),
    });
    let change = object(&["kind", "reference", "change"], &change);
    let properties = json!({
        "changes": array(&change),
        "model": of_model(text()),
        "previous_model": of_model(json!({"type": ["string", "null"]})),
    });
    object(&["model", "previous_model", "changes"], &properties)
}
