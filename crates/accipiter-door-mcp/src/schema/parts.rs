//! The pieces that the schemas of the tools share.

use serde_json::{Value, json};

/// The property that marks a field whose text comes from outside Accipiter (MCP-5.3).
const ORIGIN: &str = "x-accipiter-origin";

/// `schema`, an object, with the member `name`.
pub(crate) fn with(mut schema: Value, name: &str, member: Value) -> Value {
    if let Some(members) = schema.as_object_mut() {
        members.insert(name.to_owned(), member);
    }
    schema
}

/// A text that is not empty.
pub(super) fn text() -> Value {
    json!({"minLength": 1, "type": "string"})
}

/// An object with the members `properties`, of which it has those of `required` always.
pub(super) fn object(required: &[&str], properties: &Value) -> Value {
    json!({"properties": properties, "required": required, "type": "object"})
}

/// An array of `items`.
pub(super) fn array(items: &Value) -> Value {
    json!({"items": items, "type": "array"})
}

/// `schema`, of a field that comes from the model (MCP-5.3).
pub(super) fn of_model(schema: Value) -> Value {
    marked(schema, "model")
}

/// `schema`, of a field that comes from the data (MCP-5.3).
pub(super) fn of_data(schema: Value) -> Value {
    marked(schema, "data")
}

fn marked(mut schema: Value, origin: &str) -> Value {
    schema = with(schema, ORIGIN, json!(origin));
    schema
}
