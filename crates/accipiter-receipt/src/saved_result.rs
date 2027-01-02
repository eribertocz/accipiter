//! A result saved as the API door delivers it, as `accipiter receipt verify --result` reads it: its
//! fingerprint, recomputed (RCP-6.3, RCP-6.3a), and the receipt inside an exported file (RCP-7.4).
//!
//! The logical type of each column is read back from its Arrow type: each logical type has
//! exactly one Arrow type (Menura EXE-3.1), the one the API door writes, except a 128-bit integer,
//! which travels as `Decimal256(39, 0)` whether signed or not. A column of that type is read both
//! ways, and the result matches when one reading gives the fingerprint of the receipt.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;

use accipiter_contracts::base64::{Encoding, decode};
use accipiter_ports::EXPORTED_RECEIPT;
use arrow::array::{Array, RecordBatch, RecordBatchOptions};
use arrow::compute::cast;
use arrow::datatypes::{DataType, Field, IntervalUnit, Schema, SchemaRef, TimeUnit};
use arrow::error::ArrowError;
use arrow::ipc::convert::try_schema_from_ipc_buffer;
use arrow::ipc::reader::{FileReader, StreamReader};
use parquet::arrow::ARROW_SCHEMA_META_KEY;
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;
use parquet::file::metadata::ParquetMetaData;

use crate::arrow_rows::rows;
use crate::fingerprint::{
    Column, FingerprintAccumulator, FloatBits, IntegerBits, LogicalType, PREFIX, TimestampPrecision,
};

/// The most columns that read both ways; a result with more is not read.
const AMBIGUOUS_MAX: u32 = 8;

/// The file cannot be read as a result: it has none of its forms, a column has an Arrow type no
/// logical type takes, or it holds a value its column does not admit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResultUnreadable;

/// How a fingerprint stands with the one computed over a saved result (RCP-6.3a).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FingerprintCheck {
    /// The result has that fingerprint.
    Matches,
    /// The result has another one.
    Differs,
    /// The fingerprint is of an algorithm this version does not compute (RCP-3.4a).
    AnotherAlgorithm,
}

/// A result saved in a file, in one of the forms in which the API door delivers it: an Arrow IPC
/// stream, or an exported Parquet or Arrow file (RCP-7.4).
#[derive(Debug)]
pub struct SavedResult {
    file: File,
    form: Form,
}

/// The form of a saved result, known by its first bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Stream,
    ArrowFile,
    Parquet,
}

/// Why a fingerprint was not computed with some columns.
enum Unread {
    /// The file does not read with them.
    Unreadable,
    /// It reads, and holds what no result has.
    Altered,
}

/// The batches of a saved result.
type Batches = Box<dyn Iterator<Item = Result<RecordBatch, ArrowError>>>;

impl SavedResult {
    /// The result saved in `file`.
    ///
    /// # Errors
    ///
    /// The one of the operating system when `file` cannot be read.
    pub fn open(mut file: File) -> std::io::Result<Self> {
        let mut first = Vec::new();
        (&mut file).take(6).read_to_end(&mut first)?;
        let form = if first.starts_with(b"PAR1") {
            Form::Parquet
        } else if first.starts_with(b"ARROW1") {
            Form::ArrowFile
        } else {
            Form::Stream
        };
        Ok(Self { file, form })
    }

    /// The compact form of the receipt inside an exported file (RCP-7.1, RCP-7.2), if it has one.
    #[must_use]
    pub fn receipt(&self) -> Option<String> {
        match self.form {
            Form::Stream => None,
            Form::ArrowFile => {
                let reader = FileReader::try_new_buffered(self.beginning()?, None).ok()?;
                reader.custom_metadata().get(EXPORTED_RECEIPT).cloned()
            }
            Form::Parquet => {
                let reader = ParquetRecordBatchReaderBuilder::try_new(self.beginning()?).ok()?;
                entry(reader.metadata(), EXPORTED_RECEIPT).map(str::to_owned)
            }
        }
    }

    /// How `fingerprint` stands with that of the result (RCP-3, RCP-6.3a).
    ///
    /// # Errors
    ///
    /// [`ResultUnreadable`] when the file cannot be read as a result, whatever the algorithm of
    /// `fingerprint`.
    pub fn check_fingerprint(
        &self,
        fingerprint: &str,
    ) -> Result<FingerprintCheck, ResultUnreadable> {
        let (schema, _) = self.read().ok_or(ResultUnreadable)?;
        let mut readable = false;
        for columns in readings(&schema)? {
            match self.fingerprint_as(&columns) {
                Ok(computed) if computed == fingerprint => return Ok(FingerprintCheck::Matches),
                Ok(_) | Err(Unread::Altered) => readable = true,
                Err(Unread::Unreadable) => {}
            }
        }
        if !readable {
            Err(ResultUnreadable)
        } else if fingerprint.starts_with(PREFIX) {
            Ok(FingerprintCheck::Differs)
        } else {
            Ok(FingerprintCheck::AnotherAlgorithm)
        }
    }

    /// The fingerprint of the result read with `columns`.
    fn fingerprint_as(&self, columns: &[Column]) -> Result<String, Unread> {
        let unreadable = || Unread::Unreadable;
        let (schema, batches) = self.read().ok_or_else(unreadable)?;
        let mut accumulator =
            FingerprintAccumulator::new(columns).map_err(|_| Unread::Unreadable)?;
        for batch in batches {
            let batch = batch.map_err(|_| Unread::Unreadable)?;
            let batch = of_schema(&batch, &schema)?;
            for row in rows(&batch, columns).map_err(|_| Unread::Unreadable)? {
                accumulator.add_row(&row).map_err(|_| Unread::Unreadable)?;
            }
        }
        Ok(accumulator.finish().as_str().to_owned())
    }

    /// The schema of the result and its batches, which have that of the file.
    fn read(&self) -> Option<(SchemaRef, Batches)> {
        let file = self.beginning()?;
        let (schema, batches): (_, Batches) = match self.form {
            Form::Stream => {
                let reader = StreamReader::try_new_buffered(file, None).ok()?;
                (reader.schema(), Box::new(reader))
            }
            Form::ArrowFile => {
                let reader = FileReader::try_new_buffered(file, None).ok()?;
                (reader.schema(), Box::new(reader))
            }
            Form::Parquet => {
                let reader = ParquetRecordBatchReaderBuilder::try_new(file).ok()?;
                let result = entry(reader.metadata(), ARROW_SCHEMA_META_KEY).and_then(arrow_schema);
                let schema = Arc::new(result_schema(reader.schema(), result.as_ref()));
                (schema, Box::new(reader.build().ok()?))
            }
        };
        Some((schema, batches))
    }

    /// The file from its first byte.
    fn beginning(&self) -> Option<File> {
        let mut file = self.file.try_clone().ok()?;
        file.seek(SeekFrom::Start(0)).ok()?;
        Some(file)
    }
}

/// The value of `key` in the metadata of a Parquet file.
fn entry<'a>(metadata: &'a ParquetMetaData, key: &str) -> Option<&'a str> {
    let entries = metadata.file_metadata().key_value_metadata()?;
    let found = entries.iter().find(|entry| entry.key == key)?;
    found.value.as_deref()
}

/// The Arrow schema that the metadata of a Parquet file writes as `encoded`.
fn arrow_schema(encoded: &str) -> Option<Schema> {
    let message = decode(encoded, Encoding::StandardPadded)?;
    try_schema_from_ipc_buffer(&message).ok()
}

/// The schema of the result that a Parquet file of `schema` holds: a timestamp in seconds is there
/// in milliseconds, and `result`, the Arrow schema of its metadata, keeps its unit (JOB-5.2b).
fn result_schema(schema: &Schema, result: Option<&Schema>) -> Schema {
    let fields = schema.fields().iter().enumerate().map(|(index, field)| {
        let stated = result.and_then(|result| result.fields().get(index));
        let data_type = stated.map_or_else(
            || field.data_type().clone(),
            |stated| of_the_result(field.data_type(), stated.data_type()),
        );
        field.as_ref().clone().with_data_type(data_type)
    });
    Schema::new(fields.collect::<Vec<_>>())
}

/// The type of the result that is `stored` in the file, when the metadata states `stated`.
fn of_the_result(stored: &DataType, stated: &DataType) -> DataType {
    match (stored, stated) {
        (
            DataType::Timestamp(TimeUnit::Millisecond, zone),
            DataType::Timestamp(TimeUnit::Second, _),
        ) => DataType::Timestamp(TimeUnit::Second, zone.clone()),
        (DataType::List(element), DataType::List(stated)) => {
            let data_type = of_the_result(element.data_type(), stated.data_type());
            DataType::List(Arc::new(element.as_ref().clone().with_data_type(data_type)))
        }
        _ => stored.clone(),
    }
}

/// `batch` with the types of `schema`, when it loses nothing with them.
fn of_schema(batch: &RecordBatch, schema: &SchemaRef) -> Result<RecordBatch, Unread> {
    let mut columns = Vec::with_capacity(batch.num_columns());
    for (column, field) in batch.columns().iter().zip(schema.fields()) {
        let (stored, stated) = (column.data_type(), field.data_type());
        if stored == stated {
            columns.push(Arc::clone(column));
            continue;
        }
        let read = cast(column, stated).map_err(|_| Unread::Unreadable)?;
        if cast(&read, stored).is_ok_and(|again| again.to_data() == column.to_data()) {
            columns.push(read);
        } else {
            return Err(Unread::Altered);
        }
    }
    let rows = RecordBatchOptions::new().with_row_count(Some(batch.num_rows()));
    RecordBatch::try_new_with_options(Arc::clone(schema), columns, &rows)
        .map_err(|_| Unread::Unreadable)
}

/// Every reading of the columns of `schema`: one per choice of signed or unsigned for each
/// 128-bit integer.
fn readings(schema: &Schema) -> Result<Vec<Vec<Column>>, ResultUnreadable> {
    let ambiguous = schema
        .fields()
        .iter()
        .map(|field| wide_integers(field.data_type()))
        .sum::<u32>();
    if ambiguous > AMBIGUOUS_MAX {
        return Err(ResultUnreadable);
    }
    (0..1_u32 << ambiguous)
        .map(|choice| {
            let mut choices = Choices(choice);
            schema
                .fields()
                .iter()
                .map(|field| column(field, &mut choices))
                .collect::<Option<Vec<_>>>()
                .ok_or(ResultUnreadable)
        })
        .collect()
}

/// The 128-bit integers in an Arrow type, its list elements included.
fn wide_integers(data_type: &DataType) -> u32 {
    match data_type {
        DataType::Decimal256(39, 0) => 1,
        DataType::List(element) => wide_integers(element.data_type()),
        _ => 0,
    }
}

/// The signedness of each 128-bit integer of a reading, one bit each, lowest first.
struct Choices(u32);

impl Choices {
    fn next_signed(&mut self) -> bool {
        let signed = self.0 & 1 == 0;
        self.0 >>= 1;
        signed
    }
}

fn column(field: &Field, choices: &mut Choices) -> Option<Column> {
    Some(Column {
        name: field.name().clone(),
        logical_type: logical_type(field.data_type(), choices)?,
        nullable: field.is_nullable(),
    })
}

/// The logical type whose Arrow type is `data_type` (Menura EXE-3.1).
fn logical_type(data_type: &DataType, choices: &mut Choices) -> Option<LogicalType> {
    let integer = |bits, signed| Some(LogicalType::Integer { bits, signed });
    match data_type {
        DataType::Boolean => Some(LogicalType::Boolean),
        DataType::Int8 => integer(IntegerBits::Eight, true),
        DataType::Int16 => integer(IntegerBits::Sixteen, true),
        DataType::Int32 => integer(IntegerBits::ThirtyTwo, true),
        DataType::Int64 => integer(IntegerBits::SixtyFour, true),
        DataType::UInt8 => integer(IntegerBits::Eight, false),
        DataType::UInt16 => integer(IntegerBits::Sixteen, false),
        DataType::UInt32 => integer(IntegerBits::ThirtyTwo, false),
        DataType::UInt64 => integer(IntegerBits::SixtyFour, false),
        DataType::Decimal256(39, 0) => {
            integer(IntegerBits::OneHundredTwentyEight, choices.next_signed())
        }
        DataType::Decimal128(precision, scale) => Some(LogicalType::Decimal {
            precision: *precision,
            scale: u8::try_from(*scale).ok()?,
        }),
        DataType::Float32 => Some(LogicalType::Float {
            bits: FloatBits::ThirtyTwo,
        }),
        DataType::Float64 => Some(LogicalType::Float {
            bits: FloatBits::SixtyFour,
        }),
        DataType::Utf8 => Some(LogicalType::Text),
        DataType::Binary => Some(LogicalType::Binary),
        DataType::FixedSizeBinary(16) => Some(LogicalType::Uuid),
        DataType::Date32 => Some(LogicalType::Date),
        DataType::Time64(TimeUnit::Microsecond) => Some(LogicalType::Time),
        DataType::Interval(IntervalUnit::MonthDayNano) => Some(LogicalType::Interval),
        DataType::Timestamp(unit, zone) => Some(LogicalType::Timestamp {
            precision: precision(*unit),
            with_time_zone: zone.is_some(),
        }),
        DataType::List(element) => Some(LogicalType::List {
            element: Box::new(logical_type(element.data_type(), choices)?),
        }),
        _ => None,
    }
}

const fn precision(unit: TimeUnit) -> TimestampPrecision {
    match unit {
        TimeUnit::Second => TimestampPrecision::Seconds,
        TimeUnit::Millisecond => TimestampPrecision::Milliseconds,
        TimeUnit::Microsecond => TimestampPrecision::Microseconds,
        TimeUnit::Nanosecond => TimestampPrecision::Nanoseconds,
    }
}

#[cfg(test)]
mod tests;
