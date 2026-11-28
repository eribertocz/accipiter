//! Canonical JSON, the JSON Canonicalization Scheme of RFC 8785 (TEC-4).
//!
//! - Object members are sorted by the UTF-16 code units of their names (RFC 8785, 3.2.3).
//! - Strings are escaped as RFC 8785, 3.2.2.2 says: `"` and `\` with a backslash; the controls
//!   U+0008, U+0009, U+000A, U+000C and U+000D as `\b`, `\t`, `\n`, `\f` and `\r`; every other
//!   control below U+0020 as `\u00xx` in lowercase hexadecimal; every other character as itself.
//! - Numbers are written in the ECMAScript form of RFC 8785, 3.2.2.3 (see [`number`]).
//! - No whitespace is written between tokens.

mod number;

use std::fmt;

use serde::Serialize;
use serde_json::{Map, Value};

/// Why a value has no canonical form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanonicalError {
    /// The value does not serialize as JSON.
    NotJson,
    /// A number is not a finite IEEE 754 double (RFC 8785, 3.2.2.3).
    NumberNotRepresentable,
}

impl fmt::Display for CanonicalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::NotJson => "the value does not serialize as JSON",
            Self::NumberNotRepresentable => "a number is not a finite IEEE 754 double",
        })
    }
}

impl std::error::Error for CanonicalError {}

/// Writes `value` in canonical JSON.
///
/// Integers are written as the IEEE 754 double nearest to them, as RFC 8785 requires: an
/// integer beyond 2^53 may not keep all its digits.
///
/// # Errors
///
/// [`CanonicalError::NumberNotRepresentable`] when a number is not a finite double.
pub fn canonical_json(value: &Value) -> Result<String, CanonicalError> {
    let mut output = String::new();
    write_value(value, &mut output)?;
    Ok(output)
}

/// Serializes `document` as JSON and writes it in canonical JSON.
///
/// # Errors
///
/// [`CanonicalError::NotJson`] when `document` does not serialize as JSON, and the errors of
/// [`canonical_json`].
pub fn to_canonical_json<T: Serialize>(document: &T) -> Result<String, CanonicalError> {
    let value = serde_json::to_value(document).map_err(|_| CanonicalError::NotJson)?;
    canonical_json(&value)
}

fn write_value(value: &Value, output: &mut String) -> Result<(), CanonicalError> {
    match value {
        Value::Null => output.push_str("null"),
        Value::Bool(true) => output.push_str("true"),
        Value::Bool(false) => output.push_str("false"),
        Value::Number(value) => {
            let double = value
                .as_f64()
                .ok_or(CanonicalError::NumberNotRepresentable)?;
            output.push_str(
                &number::ecmascript(double).ok_or(CanonicalError::NumberNotRepresentable)?,
            );
        }
        Value::String(text) => write_string(text, output),
        Value::Array(items) => {
            output.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                write_value(item, output)?;
            }
            output.push(']');
        }
        Value::Object(members) => write_object(members, output)?,
    }
    Ok(())
}

fn write_object(members: &Map<String, Value>, output: &mut String) -> Result<(), CanonicalError> {
    let mut sorted: Vec<(&String, &Value)> = members.iter().collect();
    sorted.sort_by(|(left, _), (right, _)| left.encode_utf16().cmp(right.encode_utf16()));
    output.push('{');
    for (index, (name, member)) in sorted.into_iter().enumerate() {
        if index > 0 {
            output.push(',');
        }
        write_string(name, output);
        output.push(':');
        write_value(member, output)?;
    }
    output.push('}');
    Ok(())
}

fn write_string(text: &str, output: &mut String) {
    output.push('"');
    for character in text.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\u{8}' => output.push_str("\\b"),
            '\t' => output.push_str("\\t"),
            '\n' => output.push_str("\\n"),
            '\u{c}' => output.push_str("\\f"),
            '\r' => output.push_str("\\r"),
            control if control < '\u{20}' => {
                output.push_str("\\u00");
                output.push(hex_digit(u32::from(control) >> 4));
                output.push(hex_digit(u32::from(control) & 0xF));
            }
            other => output.push(other),
        }
    }
    output.push('"');
}

/// The lowercase hexadecimal digit of `nibble`, which is below 16.
fn hex_digit(nibble: u32) -> char {
    char::from_digit(nibble, 16).unwrap_or('0')
}
