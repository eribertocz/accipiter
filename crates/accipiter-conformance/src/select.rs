//! The variables of a case: the values that `save` takes from an answer by their path, and the
//! `${name}` that later steps write in their place (CFS-3).

use std::collections::BTreeMap;

use accipiter_contracts::base64::decode_url;
use serde_json::Value;

/// The values saved by the steps of a case, by the name of their variable.
pub type Variables = BTreeMap<String, Value>;

/// Whether `text` is a path: `$`, and then members after a `.` and positions between brackets.
#[must_use]
pub fn is_path(text: &str) -> bool {
    parts(text).is_some()
}

/// One part of a path.
enum Part<'a> {
    /// `.name`.
    Member(&'a str),
    /// `[0]`.
    Position(usize),
}

/// The parts of the path `text`.
fn parts(text: &str) -> Option<Vec<Part<'_>>> {
    let mut rest = text.strip_prefix('$')?;
    let mut parts = Vec::new();
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('.') {
            let end = after.find(['.', '[']).unwrap_or(after.len());
            let (name, next) = after.split_at(end);
            if name.is_empty() {
                return None;
            }
            parts.push(Part::Member(name));
            rest = next;
        } else {
            let (position, next) = rest.strip_prefix('[')?.split_once(']')?;
            parts.push(Part::Position(position.parse().ok()?));
            rest = next;
        }
    }
    Some(parts)
}

/// The value at `path` of `document`. A path enters a signed document, such as the receipt of a
/// result, as if it were its payload.
#[must_use]
pub fn selected(document: &Value, path: &str) -> Option<Value> {
    let mut found = document.clone();
    for part in parts(path)? {
        if let Some(payload) = found.as_str().and_then(signed) {
            found = payload;
        }
        found = match part {
            Part::Member(name) => found.get(name)?.clone(),
            Part::Position(position) => found.get(position)?.clone(),
        };
    }
    Some(found)
}

/// The JSON payload of the compact JWS `text`, if it is one.
#[must_use]
pub fn signed(text: &str) -> Option<Value> {
    let mut parts = text.split('.');
    let (_, payload, _) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    serde_json::from_slice(&decode_url(payload)?).ok()
}

/// The payload of every signed document that `document` holds, which its own text only has encoded.
#[must_use]
pub fn payloads(document: &Value) -> Vec<Value> {
    match document {
        Value::String(text) => signed(text).into_iter().collect(),
        Value::Array(items) => items.iter().flat_map(payloads).collect(),
        Value::Object(members) => members.values().flat_map(payloads).collect(),
        _ => Vec::new(),
    }
}

/// `value` with every `${name}` of its texts replaced by the variable it names.
///
/// # Errors
///
/// The first name that no variable has.
pub fn replaced(value: &Value, variables: &Variables) -> Result<Value, String> {
    match value {
        Value::String(text) => replaced_text(text, variables),
        Value::Array(items) => {
            let items = items.iter().map(|item| replaced(item, variables));
            items.collect::<Result<_, _>>().map(Value::Array)
        }
        Value::Object(members) => {
            let members = members.iter().map(|(name, member)| {
                let member = replaced(member, variables)?;
                Ok((name.clone(), member))
            });
            members.collect::<Result<_, _>>().map(Value::Object)
        }
        _ => Ok(value.clone()),
    }
}

/// `text` with its variables. A text that is one variable and nothing else takes its value as it
/// is; within a longer text, a value that is not a text is written as JSON.
fn replaced_text(text: &str, variables: &Variables) -> Result<Value, String> {
    let find = |name: &str| variables.get(name).ok_or_else(|| name.to_owned());
    let whole = text
        .strip_prefix("${")
        .and_then(|rest| rest.strip_suffix('}'));
    if let Some(name) = whole.filter(|name| !name.contains('}')) {
        return find(name).cloned();
    }
    let mut written = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("${") {
        let Some((name, next)) = after.split_once('}') else {
            break;
        };
        written.push_str(before);
        match find(name)? {
            Value::String(value) => written.push_str(value),
            value => written.push_str(&value.to_string()),
        }
        rest = next;
    }
    written.push_str(rest);
    Ok(Value::String(written))
}

#[cfg(test)]
mod tests {
    use accipiter_contracts::base64::encode_url;
    use serde_json::json;

    use super::*;

    #[test]
    fn cfs_3_a_path_enters_members_positions_and_signed_documents() {
        let payload = encode_url(br#"{"result":{"fingerprint":"acc-fp2:ab"}}"#);
        let document = json!({"receipt": format!("e30.{payload}.c2ln"), "rows": [[1, "x"]]});
        let at = |path| selected(&document, path);
        assert_eq!(
            at("$.receipt.result.fingerprint"),
            Some(json!("acc-fp2:ab"))
        );
        assert_eq!(at("$.rows[0][1]"), Some(json!("x")));
        assert_eq!(at("$"), Some(document.clone()));
        assert_eq!(at("$.rows[1]"), None);
        let held = json!({"result": {"fingerprint": "acc-fp2:ab"}});
        assert_eq!(payloads(&document), [held]);
        assert!(
            ["ticket", "$ticket", "$..a", "$[x]", "$.a["]
                .iter()
                .all(|path| !is_path(path))
        );
    }

    #[test]
    fn cfs_3_a_variable_is_replaced_wherever_a_text_names_it() {
        let variables = Variables::from([("t".to_owned(), json!("T")), ("n".to_owned(), json!(3))]);
        let value = json!({"a": ["${t}", "${n}", "x${t}-${n}${t}"], "b": 1});
        let expected = json!({"a": ["T", 3, "xT-3T"], "b": 1});
        assert_eq!(replaced(&value, &variables), Ok(expected));
        assert_eq!(replaced(&json!("${z}"), &variables), Err("z".to_owned()));
        assert_eq!(replaced(&json!("a${z}"), &variables), Err("z".to_owned()));
    }
}
