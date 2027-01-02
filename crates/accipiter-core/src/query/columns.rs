//! The Arrow types of the columns of a result that no batch carries.

use std::sync::Arc;

use accipiter_ports::ResultColumn;
use arrow::datatypes::{DataType, Field, IntervalUnit, Schema, TimeUnit};
use serde_json::Value;

/// The Arrow schema of `columns`, each logical type with the one Arrow type the executors deliver
/// for it (Menura EXE-3.1); a timestamp with time zone takes the zone `UTC`. `None` for a type
/// without one.
#[must_use]
pub fn arrow_schema(columns: &[ResultColumn]) -> Option<Schema> {
    let fields = columns
        .iter()
        .map(|column| {
            arrow_type(&column.logical_type)
                .map(|data_type| Field::new(column.name.clone(), data_type, column.nullable))
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Schema::new(fields))
}

/// The Arrow type of a logical type, `kind` and its parameters as the plan writes them.
fn arrow_type(logical: &Value) -> Option<DataType> {
    let unsigned = |name: &str| logical.get(name).and_then(Value::as_u64);
    let kind = logical.get("kind").and_then(Value::as_str)?;
    Some(match kind {
        "boolean" => DataType::Boolean,
        "integer" => {
            let signed = logical.get("signed").and_then(Value::as_bool)?;
            integer_type(unsigned("bits")?, signed)?
        }
        "decimal" => DataType::Decimal128(
            u8::try_from(unsigned("precision")?).ok()?,
            i8::try_from(unsigned("scale")?).ok()?,
        ),
        "float" => match unsigned("bits")? {
            32 => DataType::Float32,
            64 => DataType::Float64,
            _ => return None,
        },
        "text" => DataType::Utf8,
        "binary" => DataType::Binary,
        "uuid" => DataType::FixedSizeBinary(16),
        "date" => DataType::Date32,
        "time" => DataType::Time64(TimeUnit::Microsecond),
        "interval" => DataType::Interval(IntervalUnit::MonthDayNano),
        "timestamp" => timestamp_type(logical)?,
        "list" => {
            let element = arrow_type(logical.get("element")?)?;
            DataType::List(Arc::new(Field::new("item", element, true)))
        }
        _ => return None,
    })
}

fn integer_type(bits: u64, signed: bool) -> Option<DataType> {
    Some(match (bits, signed) {
        (8, true) => DataType::Int8,
        (16, true) => DataType::Int16,
        (32, true) => DataType::Int32,
        (64, true) => DataType::Int64,
        (8, false) => DataType::UInt8,
        (16, false) => DataType::UInt16,
        (32, false) => DataType::UInt32,
        (64, false) => DataType::UInt64,
        (128, _) => DataType::Decimal256(39, 0),
        _ => return None,
    })
}

fn timestamp_type(logical: &Value) -> Option<DataType> {
    let unit = match logical.get("precision").and_then(Value::as_str) {
        Some("s") => TimeUnit::Second,
        Some("ms") => TimeUnit::Millisecond,
        Some("us") => TimeUnit::Microsecond,
        Some("ns") => TimeUnit::Nanosecond,
        _ => return None,
    };
    let zoned = logical.get("with_time_zone").and_then(Value::as_bool)?;
    Some(DataType::Timestamp(unit, zoned.then(|| "UTC".into())))
}

/// Whether the logical type `logical` is an interval, or a list of them.
pub(super) fn holds_interval(logical: &Value) -> bool {
    logical.get("kind").and_then(Value::as_str) == Some("interval")
        || logical.get("element").is_some_and(holds_interval)
}
