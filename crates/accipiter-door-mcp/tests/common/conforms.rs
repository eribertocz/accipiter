//! A check of the documents of the tools against their `outputSchema`, and of the origin of their
//! texts (MCP-3.5, MCP-5.3). It knows every keyword that the schemas use, and fails on any other.

use serde_json::Value;

/// The keywords that only describe, and `format` and `pattern`, whose types the core checks.
const DESCRIPTIVE: [&str; 4] = ["$defs", "format", "pattern", "x-accipiter-origin"];

/// Checks that `value`, at `place`, meets `schema`, which declares every member it has.
pub fn check(schema: &Value, value: &Value, place: &str) {
    for (keyword, expected) in schema.as_object().unwrap() {
        let meets = match keyword.as_str() {
            "type" => is_of_type(expected, value),
            "const" => expected == value,
            "enum" => expected.as_array().unwrap().contains(value),
            "minLength" => value.as_str().is_none_or(|text| !text.is_empty()),
            "minimum" => value
                .as_f64()
                .is_none_or(|number| number >= expected.as_f64().unwrap()),
            "maxItems" => value
                .as_array()
                .is_none_or(|items| items.len() as u64 <= expected.as_u64().unwrap()),
            "uniqueItems" => value.as_array().is_none_or(|items| {
                (1..items.len()).all(|index| !items[..index].contains(&items[index]))
            }),
            "required" => has(expected, value),
            "anyOf" => {
                let ways = expected.as_array().unwrap();
                ways.iter().any(|way| has(&way["required"], value))
            }
            "items" => {
                for (index, item) in value.as_array().into_iter().flatten().enumerate() {
                    check(expected, item, &format!("{place}/{index}"));
                }
                true
            }
            "properties" => {
                check_members(schema, value, place);
                true
            }
            "additionalProperties" => {
                if schema.get("properties").is_none() {
                    for (name, member) in value.as_object().unwrap() {
                        check(expected, member, &format!("{place}/{name}"));
                    }
                }
                true
            }
            other => {
                assert!(DESCRIPTIVE.contains(&other), "{other} is not known");
                true
            }
        };
        assert!(meets, "{place}: {value} against {keyword}: {expected}");
    }
}

/// Checks each member of `value`, an object whose schema `schema` declares members.
fn check_members(schema: &Value, value: &Value, place: &str) {
    for (name, member) in value.as_object().into_iter().flatten() {
        let declared = schema["properties"].get(name);
        let declared = declared.or_else(|| schema.get("additionalProperties"));
        let place = format!("{place}/{name}");
        let declared = declared.unwrap_or_else(|| panic!("{place} is not declared"));
        check(declared, member, &place);
    }
}

fn has(required: &Value, value: &Value) -> bool {
    let mut names = required.as_array().unwrap().iter();
    value.is_null() || names.all(|name| value.get(name.as_str().unwrap()).is_some())
}

fn is_of_type(expected: &Value, value: &Value) -> bool {
    let is = |name: &Value| match name.as_str().unwrap() {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "integer" => value.is_i64() || value.is_u64(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        other => panic!("{other} is not known"),
    };
    match expected {
        Value::Array(names) => names.iter().any(is),
        name => is(name),
    }
}

/// The origin that `schema` gives to each text of `value` that contains `text`, `None` for a field
/// without a mark.
pub fn origins(schema: &Value, value: &Value, text: &str) -> Vec<Option<String>> {
    let mut found = Vec::new();
    collect(schema, value, text, None, &mut found);
    found
}

fn collect(
    schema: &Value,
    value: &Value,
    text: &str,
    outer: Option<&str>,
    found: &mut Vec<Option<String>>,
) {
    let origin = schema["x-accipiter-origin"].as_str().or(outer);
    match value {
        Value::String(whole) if whole.contains(text) => found.push(origin.map(str::to_owned)),
        Value::Array(items) => {
            for item in items {
                collect(&schema["items"], item, text, origin, found);
            }
        }
        Value::Object(members) => {
            for (name, member) in members {
                let declared = schema["properties"].get(name);
                let declared = declared.unwrap_or(&schema["additionalProperties"]);
                collect(declared, member, text, origin, found);
            }
        }
        _ => {}
    }
}
