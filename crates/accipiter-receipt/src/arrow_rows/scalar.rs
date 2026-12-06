//! The values of an Arrow column of a scalar logical type (Menura EXE-3.1, RCP-3.3).

use arrow::array::{
    Array, BinaryArray, BooleanArray, Date32Array, Decimal128Array, Decimal256Array,
    FixedSizeBinaryArray, Float32Array, Float64Array, Int8Array, Int16Array, Int32Array,
    Int64Array, IntervalMonthDayNanoArray, StringArray, Time64MicrosecondArray,
    TimestampMicrosecondArray, TimestampMillisecondArray, TimestampNanosecondArray,
    TimestampSecondArray, UInt8Array, UInt16Array, UInt32Array, UInt64Array,
};
use arrow::datatypes::DataType;

use super::Mismatch;
use crate::fingerprint::{
    Decimal, FloatBits, Integer, Integer128, IntegerBits, Interval, LogicalType,
    TimestampPrecision, Value,
};

/// The values of `array`, of the scalar `logical_type`.
pub(super) fn values(
    array: &dyn Array,
    logical_type: &LogicalType,
) -> Result<Vec<Value>, Mismatch> {
    match logical_type {
        LogicalType::Boolean => each(array, |a: &BooleanArray, i| Ok(Value::Boolean(a.value(i)))),
        LogicalType::Integer { bits, signed } => integers(array, *bits, *signed),
        LogicalType::Decimal { scale, .. } => decimals(array, *scale),
        LogicalType::Float {
            bits: FloatBits::ThirtyTwo,
        } => each(array, |a: &Float32Array, i| {
            Ok(Value::Float(f64::from(a.value(i))))
        }),
        LogicalType::Float {
            bits: FloatBits::SixtyFour,
        } => each(array, |a: &Float64Array, i| Ok(Value::Float(a.value(i)))),
        LogicalType::Text => each(array, |a: &StringArray, i| {
            Ok(Value::Text(a.value(i).to_owned()))
        }),
        LogicalType::Binary => each(array, |a: &BinaryArray, i| {
            Ok(Value::Binary(a.value(i).to_vec()))
        }),
        LogicalType::Uuid => each(array, |a: &FixedSizeBinaryArray, i| {
            a.value(i).try_into().map(Value::Uuid).map_err(|_| Mismatch)
        }),
        LogicalType::Date => each(array, |a: &Date32Array, i| Ok(Value::Date(a.value(i)))),
        LogicalType::Time => each(array, |a: &Time64MicrosecondArray, i| {
            Ok(Value::Time(a.value(i)))
        }),
        LogicalType::Timestamp {
            precision,
            with_time_zone,
        } => timestamps(array, *precision, *with_time_zone),
        LogicalType::Interval => intervals(array),
        LogicalType::List { .. } => Err(Mismatch),
    }
}

fn decimals(array: &dyn Array, scale: u8) -> Result<Vec<Value>, Mismatch> {
    let expected = i8::try_from(scale).map_err(|_| Mismatch)?;
    each(array, |a: &Decimal128Array, i| {
        if a.scale() == expected {
            Ok(Value::Decimal(Decimal {
                scale,
                unscaled: a.value(i),
            }))
        } else {
            Err(Mismatch)
        }
    })
}

fn intervals(array: &dyn Array) -> Result<Vec<Value>, Mismatch> {
    each(array, |a: &IntervalMonthDayNanoArray, i| {
        let value = a.value(i);
        Ok(Value::Interval(Interval {
            months: value.months,
            days: value.days,
            nanoseconds: value.nanoseconds,
        }))
    })
}

/// Each value of `array`, an `A`, by `value`; null where the array is null.
fn each<A: Array + 'static>(
    array: &dyn Array,
    value: impl Fn(&A, usize) -> Result<Value, Mismatch>,
) -> Result<Vec<Value>, Mismatch> {
    let typed = array.as_any().downcast_ref::<A>().ok_or(Mismatch)?;
    (0..typed.len())
        .map(|row| {
            if typed.is_null(row) {
                Ok(Value::Null)
            } else {
                value(typed, row)
            }
        })
        .collect()
}

fn integers(array: &dyn Array, bits: IntegerBits, signed: bool) -> Result<Vec<Value>, Mismatch> {
    let integer = |value: Integer| Ok(Value::Integer(value));
    match (bits, signed) {
        (IntegerBits::Eight, true) => each(array, |a: &Int8Array, i| integer(a.value(i).into())),
        (IntegerBits::Sixteen, true) => each(array, |a: &Int16Array, i| integer(a.value(i).into())),
        (IntegerBits::ThirtyTwo, true) => {
            each(array, |a: &Int32Array, i| integer(a.value(i).into()))
        }
        (IntegerBits::SixtyFour, true) => {
            each(array, |a: &Int64Array, i| integer(a.value(i).into()))
        }
        (IntegerBits::Eight, false) => each(array, |a: &UInt8Array, i| integer(a.value(i).into())),
        (IntegerBits::Sixteen, false) => {
            each(array, |a: &UInt16Array, i| integer(a.value(i).into()))
        }
        (IntegerBits::ThirtyTwo, false) => {
            each(array, |a: &UInt32Array, i| integer(a.value(i).into()))
        }
        (IntegerBits::SixtyFour, false) => {
            each(array, |a: &UInt64Array, i| integer(a.value(i).into()))
        }
        (IntegerBits::OneHundredTwentyEight, signed) => wide_integers(array, signed),
    }
}

/// A 128-bit integer travels as `Decimal256(39, 0)` (Menura EXE-3.1).
fn wide_integers(array: &dyn Array, signed: bool) -> Result<Vec<Value>, Mismatch> {
    if array.data_type() != &DataType::Decimal256(39, 0) {
        return Err(Mismatch);
    }
    each(array, |a: &Decimal256Array, i| {
        let value = a.value(i);
        let wide = if signed {
            Integer128::Signed(value.to_i128().ok_or(Mismatch)?)
        } else {
            let bytes = value.to_le_bytes();
            let (low, high) = bytes.split_at(16);
            if high.iter().any(|byte| *byte != 0) {
                return Err(Mismatch);
            }
            Integer128::Unsigned(u128::from_le_bytes(low.try_into().map_err(|_| Mismatch)?))
        };
        Ok(Value::Integer128(wide))
    })
}

fn timestamps(
    array: &dyn Array,
    precision: TimestampPrecision,
    with_time_zone: bool,
) -> Result<Vec<Value>, Mismatch> {
    let zoned = matches!(array.data_type(), DataType::Timestamp(_, Some(_)));
    if zoned != with_time_zone {
        return Err(Mismatch);
    }
    let value = move |raw: i64| {
        Ok(if with_time_zone {
            Value::TimestampWithTimeZone(raw)
        } else {
            Value::TimestampWithoutTimeZone(raw)
        })
    };
    match precision {
        TimestampPrecision::Seconds => each(array, |a: &TimestampSecondArray, i| value(a.value(i))),
        TimestampPrecision::Milliseconds => {
            each(array, |a: &TimestampMillisecondArray, i| value(a.value(i)))
        }
        TimestampPrecision::Microseconds => {
            each(array, |a: &TimestampMicrosecondArray, i| value(a.value(i)))
        }
        TimestampPrecision::Nanoseconds => {
            each(array, |a: &TimestampNanosecondArray, i| value(a.value(i)))
        }
    }
}
