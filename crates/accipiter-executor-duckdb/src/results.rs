//! The Arrow schema of a result and the check of each batch against it (EXD-5.5, REC-8.5).
//!
//! Each column takes the Arrow type that the normative table of the executor contract gives its
//! logical type (Menura EXE-3.1), the name of its `result_schema` column and its nullability.
//! Where the engine delivers another representation of the same values, the batch is
//! converted without loss: an instant's time zone is named `UTC`, a 128-bit integer widens to
//! `Decimal256(39, 0)`, a UUID becomes its 16 bytes, and the element of a list is named `item`.
//! Any other difference is a result that does not match the plan. NaN values are not touched
//! (EXD-5.6).

use std::collections::HashMap;
use std::sync::Arc;

use arrow::array::{Array, ArrayRef, FixedSizeBinaryArray, ListArray, RecordBatch, StringArray};
use arrow::compute::cast;
use arrow::datatypes::{DataType, Field, FieldRef, IntervalUnit, Schema, SchemaRef, TimeUnit};

use crate::logical_type::{LogicalType, TimestampPrecision};
use crate::plan::ResultColumn;

/// The metadata key of an Arrow extension type.
const EXTENSION_NAME: &str = "ARROW:extension:name";
/// The canonical extension type of a UUID.
const UUID_EXTENSION: &str = "arrow.uuid";
/// The time zone of every instant (Menura EXE-3.1).
const UTC: &str = "UTC";

/// The result does not match the columns of the plan (REC-8.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchemaMismatch;

/// The Arrow schema of a result of `columns`.
///
/// # Errors
///
/// [`SchemaMismatch`] when a column has a type with no Arrow type, `unsupported`.
pub fn result_schema(columns: &[ResultColumn]) -> Result<SchemaRef, SchemaMismatch> {
    let fields = columns
        .iter()
        .map(|column| field(&column.name, &column.logical_type, column.nullable))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Arc::new(Schema::new(fields)))
}

fn field(name: &str, logical_type: &LogicalType, nullable: bool) -> Result<Field, SchemaMismatch> {
    let field = Field::new(name, data_type(logical_type)?, nullable);
    Ok(if *logical_type == LogicalType::Uuid {
        field.with_metadata(HashMap::from([(
            EXTENSION_NAME.to_owned(),
            UUID_EXTENSION.to_owned(),
        )]))
    } else {
        field
    })
}

/// The Arrow type of `logical_type` (Menura EXE-3.1, EXE-3.3).
fn data_type(logical_type: &LogicalType) -> Result<DataType, SchemaMismatch> {
    Ok(match logical_type {
        LogicalType::Boolean => DataType::Boolean,
        LogicalType::Integer { bits, signed } => integer_type(*bits, *signed)?,
        LogicalType::Decimal { precision, scale } => DataType::Decimal128(
            *precision,
            i8::try_from(*scale).map_err(|_| SchemaMismatch)?,
        ),
        LogicalType::Float { bits: 32 } => DataType::Float32,
        LogicalType::Float { bits: 64 } => DataType::Float64,
        LogicalType::Text => DataType::Utf8,
        LogicalType::Binary => DataType::Binary,
        LogicalType::Uuid => DataType::FixedSizeBinary(16),
        LogicalType::Date => DataType::Date32,
        LogicalType::Time => DataType::Time64(TimeUnit::Microsecond),
        LogicalType::Timestamp {
            precision,
            with_time_zone,
        } => DataType::Timestamp(time_unit(*precision), with_time_zone.then(|| UTC.into())),
        LogicalType::Interval => DataType::Interval(IntervalUnit::MonthDayNano),
        LogicalType::List { element } => DataType::List(Arc::new(field("item", element, true)?)),
        LogicalType::Float { .. } | LogicalType::Unsupported => return Err(SchemaMismatch),
    })
}

fn integer_type(bits: u8, signed: bool) -> Result<DataType, SchemaMismatch> {
    Ok(match (bits, signed) {
        (8, true) => DataType::Int8,
        (16, true) => DataType::Int16,
        (32, true) => DataType::Int32,
        (64, true) => DataType::Int64,
        (8, false) => DataType::UInt8,
        (16, false) => DataType::UInt16,
        (32, false) => DataType::UInt32,
        (64, false) => DataType::UInt64,
        (128, _) => DataType::Decimal256(39, 0),
        _ => return Err(SchemaMismatch),
    })
}

const fn time_unit(precision: TimestampPrecision) -> TimeUnit {
    match precision {
        TimestampPrecision::Seconds => TimeUnit::Second,
        TimestampPrecision::Milliseconds => TimeUnit::Millisecond,
        TimestampPrecision::Microseconds => TimeUnit::Microsecond,
        TimestampPrecision::Nanoseconds => TimeUnit::Nanosecond,
    }
}

/// `batch` as a batch of `schema`: the same number of columns, of the same names, each
/// converted to its Arrow type, and no NULL in a column that is not nullable.
///
/// # Errors
///
/// [`SchemaMismatch`] when the batch does not match.
pub fn conform(batch: &RecordBatch, schema: &SchemaRef) -> Result<RecordBatch, SchemaMismatch> {
    let delivered = batch.schema();
    if delivered.fields().len() != schema.fields().len() {
        return Err(SchemaMismatch);
    }
    let columns = schema
        .fields()
        .iter()
        .zip(delivered.fields())
        .zip(batch.columns())
        .map(|((expected, given), column)| {
            if expected.name() != given.name() {
                return Err(SchemaMismatch);
            }
            let converted = convert(column, expected)?;
            if !expected.is_nullable() && converted.null_count() > 0 {
                return Err(SchemaMismatch);
            }
            Ok(converted)
        })
        .collect::<Result<Vec<_>, _>>()?;
    RecordBatch::try_new(schema.clone(), columns).map_err(|_| SchemaMismatch)
}

/// `column` with the type of `expected`, converted without loss.
fn convert(column: &ArrayRef, expected: &FieldRef) -> Result<ArrayRef, SchemaMismatch> {
    let target = expected.data_type();
    match (column.data_type(), target) {
        (given, target) if given == target => Ok(column.clone()),
        (DataType::Timestamp(given, Some(_)), DataType::Timestamp(unit, Some(_)))
            if given == unit =>
        {
            cast(column, target).map_err(|_| SchemaMismatch)
        }
        (DataType::Decimal128(_, 0), DataType::Decimal256(39, 0)) => {
            cast(column, target).map_err(|_| SchemaMismatch)
        }
        (DataType::Utf8, DataType::FixedSizeBinary(16)) => uuid_bytes(column),
        (DataType::List(_), DataType::List(element)) => list(column, element),
        _ => Err(SchemaMismatch),
    }
}

/// The 16 bytes of each canonical UUID text, in the order of the text.
fn uuid_bytes(column: &ArrayRef) -> Result<ArrayRef, SchemaMismatch> {
    let texts = column
        .as_any()
        .downcast_ref::<StringArray>()
        .ok_or(SchemaMismatch)?;
    let values = texts
        .iter()
        .map(|text| text.map(uuid_from_text).transpose())
        .collect::<Result<Vec<_>, _>>()?;
    FixedSizeBinaryArray::try_from_sparse_iter_with_size(values.into_iter(), 16)
        .map(|array| Arc::new(array) as ArrayRef)
        .map_err(|_| SchemaMismatch)
}

fn uuid_from_text(text: &str) -> Result<[u8; 16], SchemaMismatch> {
    let digits: Vec<u8> = text.bytes().filter(|byte| *byte != b'-').collect();
    if digits.len() != 32 {
        return Err(SchemaMismatch);
    }
    let mut bytes = [0_u8; 16];
    for (byte, pair) in bytes.iter_mut().zip(digits.chunks(2)) {
        let pair = std::str::from_utf8(pair).map_err(|_| SchemaMismatch)?;
        *byte = u8::from_str_radix(pair, 16).map_err(|_| SchemaMismatch)?;
    }
    Ok(bytes)
}

/// A list whose element field becomes `element`, its values converted.
fn list(column: &ArrayRef, element: &FieldRef) -> Result<ArrayRef, SchemaMismatch> {
    let lists = column
        .as_any()
        .downcast_ref::<ListArray>()
        .ok_or(SchemaMismatch)?;
    let values = convert(lists.values(), element)?;
    ListArray::try_new(
        element.clone(),
        lists.offsets().clone(),
        values,
        lists.nulls().cloned(),
    )
    .map(|array| Arc::new(array) as ArrayRef)
    .map_err(|_| SchemaMismatch)
}

#[cfg(test)]
mod tests;
