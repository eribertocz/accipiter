//! The logical type of a result column, read from its form in a plan (`kind` and its
//! parameters, Menura CAT-4.1), as the fingerprint takes it (RCP-3.3b).

use serde_json::Value;

use crate::fingerprint::{FloatBits, IntegerBits, LogicalType, TimestampPrecision};

/// The logical type `document` writes, or `None` when it is not a type a result can have.
pub(crate) fn logical_type(document: &Value) -> Option<LogicalType> {
    let unsigned = |name: &str| document.get(name).and_then(Value::as_u64);
    Some(match document.get("kind")?.as_str()? {
        "boolean" => LogicalType::Boolean,
        "integer" => LogicalType::Integer {
            bits: integer_bits(unsigned("bits")?)?,
            signed: document.get("signed")?.as_bool()?,
        },
        "decimal" => LogicalType::Decimal {
            precision: u8::try_from(unsigned("precision")?).ok()?,
            scale: u8::try_from(unsigned("scale")?).ok()?,
        },
        "float" => LogicalType::Float {
            bits: match unsigned("bits")? {
                32 => FloatBits::ThirtyTwo,
                64 => FloatBits::SixtyFour,
                _ => return None,
            },
        },
        "text" => LogicalType::Text,
        "binary" => LogicalType::Binary,
        "uuid" => LogicalType::Uuid,
        "date" => LogicalType::Date,
        "time" => LogicalType::Time,
        "interval" => LogicalType::Interval,
        "timestamp" => LogicalType::Timestamp {
            precision: precision(document.get("precision")?.as_str()?)?,
            with_time_zone: document.get("with_time_zone")?.as_bool()?,
        },
        "list" => LogicalType::List {
            element: Box::new(logical_type(document.get("element")?)?),
        },
        _ => return None,
    })
}

const fn integer_bits(bits: u64) -> Option<IntegerBits> {
    Some(match bits {
        8 => IntegerBits::Eight,
        16 => IntegerBits::Sixteen,
        32 => IntegerBits::ThirtyTwo,
        64 => IntegerBits::SixtyFour,
        128 => IntegerBits::OneHundredTwentyEight,
        _ => return None,
    })
}

fn precision(text: &str) -> Option<TimestampPrecision> {
    Some(match text {
        "s" => TimestampPrecision::Seconds,
        "ms" => TimestampPrecision::Milliseconds,
        "us" => TimestampPrecision::Microseconds,
        "ns" => TimestampPrecision::Nanoseconds,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn rcp_3_3b_the_types_of_a_plan_are_read() {
        assert_eq!(
            logical_type(&json!({"kind": "integer", "bits": 64, "signed": true})),
            Some(LogicalType::Integer {
                bits: IntegerBits::SixtyFour,
                signed: true
            })
        );
        assert_eq!(
            logical_type(&json!({"kind": "list", "element":
                {"kind": "timestamp", "precision": "us", "with_time_zone": true}})),
            Some(LogicalType::List {
                element: Box::new(LogicalType::Timestamp {
                    precision: TimestampPrecision::Microseconds,
                    with_time_zone: true
                })
            })
        );
        assert_eq!(logical_type(&json!({"kind": "unsupported"})), None);
        assert_eq!(logical_type(&json!({"kind": "float", "bits": 16})), None);
    }
}
