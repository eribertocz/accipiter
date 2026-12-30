//! The JSON Schemas of the tools, which are constants of the code (MCP-3.3), and the check of the
//! arguments against them (check 12 of MCP-2.2a, MCP-3.5).
//!
//! The check knows the keywords that [`arguments`] writes and no other. `format` only describes: the
//! function of the tool reads the text and refuses it (MCP-6.2).

pub(crate) mod answers;
pub(crate) mod arguments;
mod parts;

pub(crate) use parts::with;

use serde_json::{Map, Value};

/// The largest integer that a number with a fraction states exactly, as every one below it.
const MOST_EXACT: u64 = (1 << 53) - 1;

/// Checks `value`, at the JSON Pointer `location`, against `schema`.
///
/// The error is the JSON Pointer of what does not meet it, which stops at the last member the
/// schema declares: it never names a member that only the client knows (MCP-5.4).
pub(crate) fn check(schema: &Value, value: &Value, location: &str) -> Result<(), String> {
    let refused = || Err(location.to_owned());
    if !is_of_type(schema, value) || !is_listed(schema, value) {
        return refused();
    }
    match value {
        Value::Object(members) => check_members(schema, members, location),
        Value::Array(items) => check_items(schema, items, location),
        Value::String(text) if !holds(schema, "Length", text.chars().count()) => refused(),
        Value::Number(number) => {
            let minimum = schema.get("minimum").and_then(Value::as_f64);
            let below = |minimum| number.as_f64().is_none_or(|number| number < minimum);
            if minimum.is_some_and(below) {
                return refused();
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Writes each integer of `value`, which meets `schema`, without a fraction: `100.0` is the integer
/// that the schema admits, and the functions read `100` (MCP-6.2). One too large to be exact stays as
/// it is, for the function to refuse.
pub(crate) fn write_integers(schema: &Value, value: &mut Value) {
    match value {
        Value::Object(members) => {
            for (name, member) in members {
                let declared = schema.get("properties").and_then(|all| all.get(name));
                if let Some(schema) = declared {
                    write_integers(schema, member);
                }
            }
        }
        Value::Array(items) => {
            if let Some(schema) = schema.get("items") {
                for item in items {
                    write_integers(schema, item);
                }
            }
        }
        Value::Number(number) if number.is_f64() && schema["type"] == "integer" => {
            if let Ok(integer) =
                format!("{:.0}", number.as_f64().unwrap_or(f64::NAN)).parse::<i64>()
                && integer.unsigned_abs() <= MOST_EXACT
            {
                *value = integer.into();
            }
        }
        _ => {}
    }
}

/// Whether `value` has the `type` of `schema`, if it states one.
fn is_of_type(schema: &Value, value: &Value) -> bool {
    match schema.get("type").and_then(Value::as_str) {
        Some("object") => value.is_object(),
        Some("array") => value.is_array(),
        Some("string") => value.is_string(),
        // A number without a fraction is an integer, however it is written.
        Some("integer") => value.as_f64().is_some_and(|number| number.fract() == 0.0),
        Some(_) => false,
        None => true,
    }
}

/// Whether `value` is one of the `enum` of `schema`, if it states one.
fn is_listed(schema: &Value, value: &Value) -> bool {
    let listed = schema.get("enum").and_then(Value::as_array);
    listed.is_none_or(|listed| listed.contains(value))
}

/// Whether `size` is within the `min` and the `max` of `keyword` of `schema`.
fn holds(schema: &Value, keyword: &str, size: usize) -> bool {
    let limit = |bound: &str| {
        let limit = schema.get(format!("{bound}{keyword}"));
        let limit = limit.and_then(Value::as_u64);
        limit.and_then(|limit| usize::try_from(limit).ok())
    };
    limit("min").is_none_or(|least| size >= least) && limit("max").is_none_or(|most| size <= most)
}

/// Checks the members of an object: those required, those the schema does not declare, and each
/// one that it declares.
fn check_members(
    schema: &Value,
    members: &Map<String, Value>,
    location: &str,
) -> Result<(), String> {
    let at = |name: &str| format!("{location}/{name}");
    let required = schema.get("required").and_then(Value::as_array);
    let mut required = required.into_iter().flatten().filter_map(Value::as_str);
    if let Some(missing) = required.find(|name| !members.contains_key(*name)) {
        return Err(at(missing));
    }
    let Some(declared) = schema.get("properties").and_then(Value::as_object) else {
        return Ok(());
    };
    if members.keys().any(|name| !declared.contains_key(name)) {
        return Err(location.to_owned());
    }
    let given = |(name, schema)| Some((name, schema, members.get(name)?));
    let mut given = declared.iter().filter_map(given);
    given.try_for_each(|(name, schema, value)| check(schema, value, &at(name)))
}

/// Checks the number of the items of an array, that they are different, and each one.
fn check_items(schema: &Value, items: &[Value], location: &str) -> Result<(), String> {
    let is_repeated = |(index, item)| items.iter().take(index).any(|earlier| earlier == item);
    let unique = schema.get("uniqueItems") == Some(&Value::Bool(true));
    if !holds(schema, "Items", items.len()) || unique && items.iter().enumerate().any(is_repeated) {
        return Err(location.to_owned());
    }
    let Some(each) = schema.get("items") else {
        return Ok(());
    };
    let mut items = items.iter().enumerate();
    items.try_for_each(|(index, item)| check(each, item, &format!("{location}/{index}")))
}

#[cfg(test)]
mod tests;
