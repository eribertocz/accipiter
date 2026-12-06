//! The Arrow IPC stream of a result: its schema, its batches as they pass and the end-of-stream
//! marker, written only once the result is complete (API-3.3, API-3.7, API-3.8).
//!
//! The schema is that of the first batch. A result without any batch takes the schema of its
//! columns, each logical type with the one Arrow type the executors deliver for it (Menura
//! EXE-3.1); a timestamp with time zone takes the zone `UTC`.

use std::sync::Arc;

use accipiter_core::interfaces::ResultColumn;
use arrow::array::RecordBatch;
use arrow::datatypes::{DataType, Field, IntervalUnit, Schema, TimeUnit};
use arrow::ipc::writer::StreamWriter;
use serde_json::Value;

/// The stream could not be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EncodeError;

/// The writer of one Arrow IPC stream, which hands over its bytes as they are written.
pub(crate) struct ArrowEncoder {
    columns: Vec<ResultColumn>,
    writer: Option<StreamWriter<Vec<u8>>>,
}

impl ArrowEncoder {
    /// The writer of a result with the columns `columns`.
    pub(crate) const fn new(columns: Vec<ResultColumn>) -> Self {
        Self {
            columns,
            writer: None,
        }
    }

    /// The bytes of `batch`, preceded by the schema when it is the first.
    pub(crate) fn batch(&mut self, batch: &RecordBatch) -> Result<Vec<u8>, EncodeError> {
        let writer = match &mut self.writer {
            Some(writer) => writer,
            None => self.writer.insert(
                StreamWriter::try_new(Vec::new(), &batch.schema()).map_err(|_| EncodeError)?,
            ),
        };
        writer.write(batch).map_err(|_| EncodeError)?;
        Ok(std::mem::take(writer.get_mut()))
    }

    /// The last bytes of a complete result: the schema if no batch came, then the end-of-stream
    /// marker.
    pub(crate) fn finish(&mut self) -> Result<Vec<u8>, EncodeError> {
        let writer = match &mut self.writer {
            Some(writer) => writer,
            None => {
                let schema = schema(&self.columns)?;
                self.writer
                    .insert(StreamWriter::try_new(Vec::new(), &schema).map_err(|_| EncodeError)?)
            }
        };
        writer.finish().map_err(|_| EncodeError)?;
        Ok(std::mem::take(writer.get_mut()))
    }
}

/// The Arrow schema of `columns`.
fn schema(columns: &[ResultColumn]) -> Result<Schema, EncodeError> {
    let fields = columns
        .iter()
        .map(|column| {
            arrow_type(&column.logical_type)
                .map(|data_type| Field::new(column.name.clone(), data_type, column.nullable))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Schema::new(fields))
}

/// The Arrow type of a logical type, `kind` and its parameters as the plan writes them.
fn arrow_type(logical: &Value) -> Result<DataType, EncodeError> {
    let unsigned = |name: &str| logical.get(name).and_then(Value::as_u64).ok_or(EncodeError);
    let kind = logical
        .get("kind")
        .and_then(Value::as_str)
        .ok_or(EncodeError)?;
    Ok(match kind {
        "boolean" => DataType::Boolean,
        "integer" => {
            let signed = logical
                .get("signed")
                .and_then(Value::as_bool)
                .ok_or(EncodeError)?;
            integer_type(unsigned("bits")?, signed)?
        }
        "decimal" => DataType::Decimal128(
            u8::try_from(unsigned("precision")?).map_err(|_| EncodeError)?,
            i8::try_from(unsigned("scale")?).map_err(|_| EncodeError)?,
        ),
        "float" => match unsigned("bits")? {
            32 => DataType::Float32,
            64 => DataType::Float64,
            _ => return Err(EncodeError),
        },
        "text" => DataType::Utf8,
        "binary" => DataType::Binary,
        "uuid" => DataType::FixedSizeBinary(16),
        "date" => DataType::Date32,
        "time" => DataType::Time64(TimeUnit::Microsecond),
        "interval" => DataType::Interval(IntervalUnit::MonthDayNano),
        "timestamp" => timestamp_type(logical)?,
        "list" => {
            let element = arrow_type(logical.get("element").ok_or(EncodeError)?)?;
            DataType::List(Arc::new(Field::new("item", element, true)))
        }
        _ => return Err(EncodeError),
    })
}

fn integer_type(bits: u64, signed: bool) -> Result<DataType, EncodeError> {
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
        _ => return Err(EncodeError),
    })
}

fn timestamp_type(logical: &Value) -> Result<DataType, EncodeError> {
    let unit = match logical.get("precision").and_then(Value::as_str) {
        Some("s") => TimeUnit::Second,
        Some("ms") => TimeUnit::Millisecond,
        Some("us") => TimeUnit::Microsecond,
        Some("ns") => TimeUnit::Nanosecond,
        _ => return Err(EncodeError),
    };
    let zoned = logical
        .get("with_time_zone")
        .and_then(Value::as_bool)
        .ok_or(EncodeError)?;
    Ok(DataType::Timestamp(unit, zoned.then(|| "UTC".into())))
}
