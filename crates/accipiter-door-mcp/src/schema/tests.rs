use serde_json::json;

use super::*;
use crate::tool::Tool;

/// The keywords that [`check`] applies.
const APPLIED: [&str; 11] = [
    "additionalProperties",
    "enum",
    "items",
    "maxItems",
    "maxLength",
    "minItems",
    "minLength",
    "minimum",
    "properties",
    "required",
    "type",
];

/// The keywords of `schema` and of the schemas in it.
fn keywords(schema: &Value) -> Vec<String> {
    let mut found: Vec<String> = schema.as_object().unwrap().keys().cloned().collect();
    let members = schema.get("properties").and_then(Value::as_object);
    let inner = members.into_iter().flat_map(Map::values);
    for inner in inner.chain(schema.get("items")) {
        found.extend(keywords(inner));
    }
    found
}

#[test]
fn mcp_3_5_every_keyword_of_an_input_schema_is_applied() {
    for tool in Tool::ALL {
        for keyword in keywords(&arguments::of(tool)) {
            let known = APPLIED.contains(&keyword.as_str());
            assert!(known || ["format", "uniqueItems"].contains(&keyword.as_str()));
        }
    }
}

#[test]
fn mcp_2_2a_the_location_is_that_of_the_first_member_that_fails() {
    let schema = json!({
        "additionalProperties": false,
        "properties": {
            "count": {"minimum": 1, "type": "integer"},
            "inner": {"properties": {"a": {"type": "string"}}, "required": ["a"], "type": "object"},
            "text": {"maxLength": 3, "minLength": 2, "type": "string"},
        },
        "required": ["text"],
        "type": "object",
    });
    let checked = |value: Value| check(&schema, &value, "");
    let at = |location: &str| Err(location.to_owned());
    // A text is measured in characters.
    assert_eq!(checked(json!({"text": "ñññ"})), Ok(()));
    assert_eq!(checked(json!({"count": 1.0, "text": "ab"})), Ok(()));
    assert_eq!(checked(json!({"text": "a"})), at("/text"));
    assert_eq!(checked(json!({"text": "abcd"})), at("/text"));
    assert_eq!(checked(json!({})), at("/text"));
    assert_eq!(checked(json!({"text": "ab", "other": 1})), at(""));
    assert_eq!(checked(json!({"count": 0, "text": "ab"})), at("/count"));
    assert_eq!(checked(json!({"count": 1.5, "text": "ab"})), at("/count"));
    assert_eq!(checked(json!({"inner": {}, "text": "ab"})), at("/inner/a"));
    let unknown = json!({"inner": {"a": "", "b": 1}, "text": "ab"});
    assert_eq!(checked(unknown), at("/inner"));
}
