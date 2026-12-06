//! The values of an Arrow column written in JSON as `contracts/result.md` says, by the Arrow type
//! each logical type has (Menura EXE-3.1). The core has already checked every batch against the
//! columns of the plan (REC-8.5).

use std::fmt::Write as _;

use arrow::array::{
    Array, BinaryArray, BooleanArray, Date32Array, Decimal128Array, Decimal256Array,
    FixedSizeBinaryArray, Float32Array, Float64Array, Int8Array, Int16Array, Int32Array,
    Int64Array, IntervalMonthDayNanoArray, ListArray, StringArray, Time64MicrosecondArray,
    TimestampMicrosecondArray, TimestampMillisecondArray, TimestampNanosecondArray,
    TimestampSecondArray, UInt8Array, UInt16Array, UInt32Array, UInt64Array,
};
use arrow::datatypes::{DataType, IntervalUnit, TimeUnit};
use serde_json::{Map, Value};

use crate::calendar::{date, time_of_day, timestamp};

/// The largest integer written as a JSON number: 2^53 − 1.
const LARGEST_EXACT: i128 = (1 << 53) - 1;

/// A column whose Arrow type no logical type of the contract has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ValueError;

/// The values of `array`, one per row; `null` where it is null.
pub(crate) fn column_values(array: &dyn Array) -> Result<Vec<Value>, ValueError> {
    match array.data_type() {
        DataType::Boolean => each(array, |a: &BooleanArray, i| Value::Bool(a.value(i))),
        DataType::Int8 => each(array, |a: &Int8Array, i| integer(a.value(i).into())),
        DataType::Int16 => each(array, |a: &Int16Array, i| integer(a.value(i).into())),
        DataType::Int32 => each(array, |a: &Int32Array, i| integer(a.value(i).into())),
        DataType::Int64 => each(array, |a: &Int64Array, i| integer(a.value(i).into())),
        DataType::UInt8 => each(array, |a: &UInt8Array, i| integer(a.value(i).into())),
        DataType::UInt16 => each(array, |a: &UInt16Array, i| integer(a.value(i).into())),
        DataType::UInt32 => each(array, |a: &UInt32Array, i| integer(a.value(i).into())),
        DataType::UInt64 => each(array, |a: &UInt64Array, i| integer(a.value(i).into())),
        DataType::Decimal256(39, 0) => each(array, |a: &Decimal256Array, i| {
            let value = a.value(i);
            value
                .to_i128()
                .map_or_else(|| Value::from(value.to_string()), integer)
        }),
        DataType::Decimal128(_, scale) => {
            let scale = u32::try_from(*scale).map_err(|_| ValueError)?;
            each(array, |a: &Decimal128Array, i| decimal(a.value(i), scale))
        }
        DataType::Float32 => each(array, |a: &Float32Array, i| float(f64::from(a.value(i)))),
        DataType::Float64 => each(array, |a: &Float64Array, i| float(a.value(i))),
        DataType::Utf8 => each(array, |a: &StringArray, i| Value::from(a.value(i))),
        DataType::Binary => each(array, |a: &BinaryArray, i| Value::from(base64(a.value(i)))),
        DataType::FixedSizeBinary(16) => each(array, |a: &FixedSizeBinaryArray, i| {
            Value::from(uuid(a.value(i)))
        }),
        DataType::Date32 => each(array, |a: &Date32Array, i| Value::from(date(a.value(i)))),
        DataType::Time64(TimeUnit::Microsecond) => each(array, |a: &Time64MicrosecondArray, i| {
            Value::from(time_of_day(a.value(i)))
        }),
        DataType::Timestamp(unit, zone) => timestamps(array, *unit, zone.is_some()),
        DataType::Interval(IntervalUnit::MonthDayNano) => {
            each(array, |a: &IntervalMonthDayNanoArray, i| {
                let value = a.value(i);
                let mut members = Map::new();
                members.insert("months".to_owned(), Value::from(value.months));
                members.insert("days".to_owned(), Value::from(value.days));
                members.insert(
                    "nanoseconds".to_owned(),
                    Value::from(value.nanoseconds.to_string()),
                );
                Value::Object(members)
            })
        }
        DataType::List(_) => lists(array),
        _ => Err(ValueError),
    }
}

/// Each value of `array`, an `A`, by `value`; null where the array is null.
fn each<A: Array + 'static>(
    array: &dyn Array,
    value: impl Fn(&A, usize) -> Value,
) -> Result<Vec<Value>, ValueError> {
    let typed = array.as_any().downcast_ref::<A>().ok_or(ValueError)?;
    Ok((0..typed.len())
        .map(|row| {
            if typed.is_null(row) {
                Value::Null
            } else {
                value(typed, row)
            }
        })
        .collect())
}

fn lists(array: &dyn Array) -> Result<Vec<Value>, ValueError> {
    let list = array
        .as_any()
        .downcast_ref::<ListArray>()
        .ok_or(ValueError)?;
    (0..list.len())
        .map(|row| {
            if list.is_null(row) {
                Ok(Value::Null)
            } else {
                column_values(list.value(row).as_ref()).map(Value::Array)
            }
        })
        .collect()
}

fn timestamps(array: &dyn Array, unit: TimeUnit, zoned: bool) -> Result<Vec<Value>, ValueError> {
    let write = move |raw: i64| Value::from(timestamp(raw, unit, zoned));
    match unit {
        TimeUnit::Second => each(array, |a: &TimestampSecondArray, i| write(a.value(i))),
        TimeUnit::Millisecond => each(array, |a: &TimestampMillisecondArray, i| write(a.value(i))),
        TimeUnit::Microsecond => each(array, |a: &TimestampMicrosecondArray, i| write(a.value(i))),
        TimeUnit::Nanosecond => each(array, |a: &TimestampNanosecondArray, i| write(a.value(i))),
    }
}

/// An integer: a number up to 2^53 − 1 in absolute value, otherwise a string of digits.
fn integer(value: i128) -> Value {
    if value.abs() <= LARGEST_EXACT {
        i64::try_from(value).map_or_else(|_| Value::from(value.to_string()), Value::from)
    } else {
        Value::from(value.to_string())
    }
}

/// A decimal of `scale` digits after the point: a leading `-` when negative, no exponent and no
/// leading zeros before a non-zero integer part.
fn decimal(unscaled: i128, scale: u32) -> Value {
    let digits = unscaled.unsigned_abs().to_string();
    let scale = usize::try_from(scale).unwrap_or(usize::MAX);
    let padded = format!("{digits:0>width$}", width = scale.saturating_add(1));
    let (whole, fraction) = padded.split_at(padded.len() - scale);
    let sign = if unscaled < 0 { "-" } else { "" };
    if scale == 0 {
        Value::from(format!("{sign}{whole}"))
    } else {
        Value::from(format!("{sign}{whole}.{fraction}"))
    }
}

/// A float: the number itself, or `"NaN"`, `"Infinity"` and `"-Infinity"` (EXE-3.4). The
/// canonical writer gives its shortest form (RFC 8785, section 3.2.2.3).
fn float(value: f64) -> Value {
    if value.is_nan() {
        Value::from("NaN")
    } else if value.is_infinite() {
        Value::from(if value > 0.0 { "Infinity" } else { "-Infinity" })
    } else {
        serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
    }
}

/// The canonical lower-case text of a UUID.
fn uuid(bytes: &[u8]) -> String {
    let hex = bytes.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    });
    [
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32],
    ]
    .join("-")
}

/// Base64 with padding (RFC 4648, section 4).
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let triple = chunk.iter().enumerate().fold(0_u32, |acc, (index, byte)| {
            acc | (u32::from(*byte) << (16 - 8 * index))
        });
        for position in 0..4 {
            if position <= chunk.len() {
                let index = usize::try_from((triple >> (18 - 6 * position)) & 0x3f).unwrap_or(0);
                text.push(char::from(ALPHABET[index]));
            } else {
                text.push('=');
            }
        }
    }
    text
}

#[cfg(test)]
mod tests;
