//! A document against the expected one (CFS-3.5).

use accipiter_contracts::canonical::canonical_json;
use serde_json::Value;

use crate::select::signed;

/// What an expected document writes in place of a value that changes on every run.
const ANY: &str = "@any";

/// How `found` differs from `expected`, each value being compared as canonical JSON writes it
/// (RFC 8785). Where the expected document has an object and the other a signed document, the
/// payload of that one is compared.
#[must_use]
pub fn differences(expected: &Value, found: &Value) -> Vec<String> {
    let mut differences = Vec::new();
    compare(expected, found, "$", &mut differences);
    differences
}

fn compare(expected: &Value, found: &Value, path: &str, differences: &mut Vec<String>) {
    match (expected, found) {
        (Value::String(any), _) if any == ANY => {}
        (Value::Object(_), Value::String(text)) => match signed(text) {
            Some(payload) => compare(expected, &payload, path, differences),
            None => differences.push(different(path)),
        },
        (Value::Object(expected), Value::Object(found)) => {
            for (name, value) in expected {
                let path = format!("{path}.{name}");
                match found.get(name) {
                    Some(found) => compare(value, found, &path, differences),
                    None => differences.push(format!("document: {path} is missing")),
                }
            }
            let extra = found.keys().filter(|name| !expected.contains_key(*name));
            differences.extend(extra.map(|name| format!("document: {path}.{name} is unexpected")));
        }
        (Value::Array(expected), Value::Array(found)) if expected.len() == found.len() => {
            for (index, (expected, found)) in expected.iter().zip(found).enumerate() {
                compare(expected, found, &format!("{path}[{index}]"), differences);
            }
        }
        _ => {
            if canonical_json(expected).ok() != canonical_json(found).ok() {
                differences.push(different(path));
            }
        }
    }
}

fn different(path: &str) -> String {
    format!("document: {path} is different")
}

#[cfg(test)]
mod tests {
    use accipiter_contracts::base64::encode_url;
    use serde_json::json;

    use super::*;

    /// No difference.
    const NONE: [&str; 0] = [];

    #[test]
    fn cfs_3_5_a_document_is_compared_whole_and_any_takes_every_value() {
        let expected = json!({"a": 1, "b": "@any", "c": [{"d": null}]});
        let found = json!({"c": [{"d": null}], "b": {"x": 1}, "a": 1.0});
        assert_eq!(differences(&expected, &found), NONE);
        let found = json!({"a": 2, "c": [{"d": null, "e": 1}]});
        let all = [
            "document: $.a is different",
            "document: $.b is missing",
            "document: $.c[0].e is unexpected",
        ];
        assert_eq!(differences(&expected, &found), all);
        assert_eq!(differences(&json!([1]), &json!([1, 2])).len(), 1);
    }

    #[test]
    fn cfs_3_5_a_signed_document_is_compared_by_its_payload() {
        let signed = format!("e30.{}.c2ln", encode_url(br#"{"rows":3}"#));
        let found = json!({ "receipt": signed });
        assert_eq!(differences(&json!({"receipt": {"rows": 3}}), &found), NONE);
        let other = differences(&json!({"receipt": {"rows": 4}}), &found);
        assert_eq!(other, ["document: $.receipt.rows is different"]);
        assert_eq!(differences(&json!({"a": {}}), &json!({"a": "x"})).len(), 1);
    }
}
