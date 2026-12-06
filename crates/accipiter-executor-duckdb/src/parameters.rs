//! The value each parameter is bound with, by the normative table of the executor contract
//! (EXD-5.2, Menura EXE-2): exact, never through a binary float unless the parameter is a
//! float, and never read under a session setting.

use duckdb::types::{Decimal, TimeUnit, Value};
use serde_json::Value as Json;

use crate::con4;
use crate::logical_type::LogicalType;
use crate::plan::PlanParameter;

/// A parameter cannot be converted by the table (EXD-5.3): `ACC_EXD_PARAMETER_TYPE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParameterTypeError;

/// The values of `parameters`, in the order of their positions, which must be 1 to n.
///
/// # Errors
///
/// [`ParameterTypeError`] when a position is missing or repeated, or a value cannot be
/// converted.
pub fn bound_values(parameters: &[PlanParameter]) -> Result<Vec<Value>, ParameterTypeError> {
    let mut ordered: Vec<&PlanParameter> = parameters.iter().collect();
    ordered.sort_by_key(|parameter| parameter.position);
    let positions_follow = ordered
        .iter()
        .zip(1_u32..)
        .all(|(parameter, expected)| parameter.position == expected);
    if !positions_follow {
        return Err(ParameterTypeError);
    }
    ordered
        .into_iter()
        .map(|parameter| value(&parameter.logical_type, &parameter.value))
        .collect()
}

/// The value of `json` of type `logical_type`. `null` is NULL whatever the type (Menura
/// EXE-2.2).
fn value(logical_type: &LogicalType, json: &Json) -> Result<Value, ParameterTypeError> {
    if json.is_null() {
        return Ok(Value::Null);
    }
    let converted = match logical_type {
        LogicalType::Boolean => json.as_bool().map(Value::Boolean),
        LogicalType::Integer { bits, signed } => integer(json, *bits, *signed),
        LogicalType::Decimal { precision, scale } => decimal(json, *precision, *scale),
        LogicalType::Float { bits } => float(json, *bits),
        LogicalType::Text => json.as_str().map(|text| Value::Text(text.to_owned())),
        LogicalType::Date => json.as_str().and_then(con4::date).map(Value::Date32),
        LogicalType::Time => json
            .as_str()
            .and_then(con4::time)
            .map(|micros| Value::Time64(TimeUnit::Microsecond, micros)),
        LogicalType::Timestamp { with_time_zone, .. } => timestamp(json, *with_time_zone),
        LogicalType::Uuid => json
            .as_str()
            .filter(|text| con4::is_uuid(text))
            .map(|text| Value::Text(text.to_owned())),
        LogicalType::List { element } => return list(element, json),
        LogicalType::Binary | LogicalType::Interval | LogicalType::Unsupported => None,
    };
    converted.ok_or(ParameterTypeError)
}

fn list(element: &LogicalType, json: &Json) -> Result<Value, ParameterTypeError> {
    let items = json.as_array().ok_or(ParameterTypeError)?;
    items
        .iter()
        .map(|item| value(element, item))
        .collect::<Result<Vec<_>, _>>()
        .map(Value::List)
}

/// A `timestamp`: the wall-clock microseconds as `TIMESTAMP`, or, with a time zone, the text
/// with `+00:00` that `TIMESTAMP WITH TIME ZONE` reads, since the binding interface has no
/// value of that type (Menura EXE-2.3).
fn timestamp(json: &Json, with_time_zone: bool) -> Option<Value> {
    let text = json.as_str()?;
    if with_time_zone {
        con4::instant_text(text).map(Value::Text)
    } else {
        con4::timestamp(text).map(|micros| Value::Timestamp(TimeUnit::Microsecond, micros))
    }
}

fn decimal(json: &Json, precision: u8, scale: u8) -> Option<Value> {
    let unscaled = con4::decimal(json.as_str()?, precision, scale)?;
    Decimal::new(precision, scale, unscaled)
        .ok()
        .map(Value::Decimal)
}

/// A float from the JSON number, read as a 32-bit or a 64-bit value from its text.
fn float(json: &Json, bits: u8) -> Option<Value> {
    let number = json.as_number()?;
    match bits {
        32 => number
            .to_string()
            .parse::<f32>()
            .ok()
            .filter(|value| value.is_finite())
            .map(Value::Float),
        64 => number
            .as_f64()
            .filter(|value| value.is_finite())
            .map(Value::Double),
        _ => None,
    }
}

/// An integer of `bits` bits from a JSON number or the string of its digits (Menura CON-4),
/// never through a float.
fn integer(json: &Json, bits: u8, signed: bool) -> Option<Value> {
    let digits = match json {
        Json::Number(number) if number.is_i64() || number.is_u64() => number.to_string(),
        Json::String(text) => text.clone(),
        _ => return None,
    };
    if signed {
        signed_integer(digits.parse::<i128>().ok()?, bits)
    } else {
        unsigned_integer(digits.parse::<u128>().ok()?, bits)
    }
}

fn signed_integer(value: i128, bits: u8) -> Option<Value> {
    match bits {
        8 => i8::try_from(value).ok().map(Value::TinyInt),
        16 => i16::try_from(value).ok().map(Value::SmallInt),
        32 => i32::try_from(value).ok().map(Value::Int),
        64 => i64::try_from(value).ok().map(Value::BigInt),
        128 => Some(Value::HugeInt(value)),
        _ => None,
    }
}

fn unsigned_integer(value: u128, bits: u8) -> Option<Value> {
    match bits {
        8 => u8::try_from(value).ok().map(Value::UTinyInt),
        16 => u16::try_from(value).ok().map(Value::USmallInt),
        32 => u32::try_from(value).ok().map(Value::UInt),
        64 => u64::try_from(value).ok().map(Value::UBigInt),
        128 => Some(Value::UHugeInt(value)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn parameter(position: u32, logical_type: Json, value: Json) -> PlanParameter {
        PlanParameter {
            position,
            logical_type: serde_json::from_value(logical_type).unwrap(),
            value,
        }
    }

    fn one(logical_type: Json, value: Json) -> Result<Value, ParameterTypeError> {
        bound_values(&[parameter(1, logical_type, value)]).map(|mut values| values.remove(0))
    }

    #[test]
    fn exd_5_1_parameters_are_bound_in_the_order_of_their_positions() {
        let text = json!({"kind": "text"});
        let values = bound_values(&[
            parameter(2, text.clone(), json!("second")),
            parameter(1, text.clone(), json!("first")),
        ])
        .unwrap();
        assert_eq!(
            values,
            [Value::Text("first".into()), Value::Text("second".into())]
        );
        assert_eq!(
            bound_values(&[parameter(2, text, json!("x"))]),
            Err(ParameterTypeError)
        );
    }

    #[test]
    fn exd_5_2_a_decimal_never_passes_through_a_float() {
        let value = one(
            json!({"kind": "decimal", "precision": 38, "scale": 2}),
            json!("123456789012345678901234567890123456.78"),
        )
        .unwrap();
        let Value::Decimal(decimal) = value else {
            panic!("a decimal");
        };
        assert_eq!(
            (decimal.width(), decimal.scale(), decimal.value()),
            (38, 2, 12_345_678_901_234_567_890_123_456_789_012_345_678)
        );
    }

    #[test]
    fn exd_5_2_integers_take_their_width_and_signedness() {
        let integer =
            |bits: u8, signed: bool| json!({"kind": "integer", "bits": bits, "signed": signed});
        assert_eq!(one(integer(8, true), json!(-128)), Ok(Value::TinyInt(-128)));
        assert_eq!(one(integer(64, false), json!(42)), Ok(Value::UBigInt(42)));
        assert_eq!(
            one(
                integer(128, true),
                json!("-170141183460469231731687303715884105728")
            ),
            Ok(Value::HugeInt(i128::MIN))
        );
        assert_eq!(
            one(integer(64, true), json!("9007199254740993")),
            Ok(Value::BigInt(9_007_199_254_740_993))
        );
    }

    #[test]
    fn exd_5_2_temporal_values_and_lists() {
        assert_eq!(
            one(json!({"kind": "date"}), json!("1970-01-11")),
            Ok(Value::Date32(10))
        );
        assert_eq!(
            one(
                json!({"kind": "timestamp", "precision": "ns", "with_time_zone": true}),
                json!("2026-01-01T00:00:00Z")
            ),
            Ok(Value::Text("2026-01-01T00:00:00+00:00".into()))
        );
        assert_eq!(
            one(
                json!({"kind": "list", "element": {"kind": "text"}}),
                json!(["a", null])
            ),
            Ok(Value::List(vec![Value::Text("a".into()), Value::Null]))
        );
        assert_eq!(one(json!({"kind": "binary"}), json!(null)), Ok(Value::Null));
        assert_eq!(
            one(json!({"kind": "float", "bits": 32}), json!(0.1)),
            Ok(Value::Float(0.1))
        );
    }

    #[test]
    fn exd_5_3_an_inconvertible_parameter_is_refused() {
        let cases = [
            (
                json!({"kind": "integer", "bits": 8, "signed": true}),
                json!(128),
            ),
            (
                json!({"kind": "integer", "bits": 32, "signed": true}),
                json!(1.5),
            ),
            (
                json!({"kind": "integer", "bits": 32, "signed": false}),
                json!(-1),
            ),
            (
                json!({"kind": "decimal", "precision": 4, "scale": 2}),
                json!(1.5),
            ),
            (json!({"kind": "date"}), json!("2026-02-30")),
            (json!({"kind": "uuid"}), json!("not-a-uuid")),
            (json!({"kind": "interval"}), json!("1 day")),
            (json!({"kind": "binary"}), json!("AA==")),
            (json!({"kind": "unsupported"}), json!(1)),
            (json!({"kind": "boolean"}), json!("true")),
            (
                json!({"kind": "list", "element": {"kind": "date"}}),
                json!(["x"]),
            ),
        ];
        for (logical_type, value) in cases {
            assert_eq!(
                one(logical_type.clone(), value),
                Err(ParameterTypeError),
                "{logical_type}"
            );
        }
    }
}
