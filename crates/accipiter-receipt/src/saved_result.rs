//! The fingerprint of a result saved as an Arrow IPC stream, as `accipiter receipt verify
//! --result` recomputes it (RCP-6.3, RCP-6.3a).
//!
//! The logical type of each column is read back from its Arrow type: each logical type has
//! exactly one Arrow type (Menura EXE-3.1), the one the API door writes, except a 128-bit integer,
//! which travels as `Decimal256(39, 0)` whether signed or not. A column of that type is read both
//! ways, and the result matches when one reading gives the fingerprint of the receipt.

use std::io::Cursor;

use arrow::datatypes::{DataType, Field, IntervalUnit, Schema, TimeUnit};
use arrow::ipc::reader::StreamReader;

use crate::arrow_rows::rows;
use crate::fingerprint::{
    Column, FingerprintAccumulator, FloatBits, IntegerBits, LogicalType, PREFIX, TimestampPrecision,
};

/// The most columns that read both ways; a stream with more is not read.
const AMBIGUOUS_MAX: u32 = 8;

/// The stream cannot be read as a result: it is not an Arrow IPC stream, a column has an Arrow
/// type no logical type takes, or it holds a value its column does not admit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamUnreadable;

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

/// How `fingerprint` stands with that of the result of the Arrow IPC stream `bytes` (RCP-3,
/// RCP-6.3a).
///
/// # Errors
///
/// [`StreamUnreadable`] when `bytes` cannot be read as a result, whatever the algorithm of
/// `fingerprint`.
pub fn check_stream_fingerprint(
    bytes: &[u8],
    fingerprint: &str,
) -> Result<FingerprintCheck, StreamUnreadable> {
    let schema = StreamReader::try_new(Cursor::new(bytes), None)
        .map_err(|_| StreamUnreadable)?
        .schema();
    let mut readable = false;
    for columns in readings(&schema)? {
        if let Some(computed) = fingerprint_as(bytes, &columns) {
            if computed == fingerprint {
                return Ok(FingerprintCheck::Matches);
            }
            readable = true;
        }
    }
    if !readable {
        Err(StreamUnreadable)
    } else if fingerprint.starts_with(PREFIX) {
        Ok(FingerprintCheck::Differs)
    } else {
        Ok(FingerprintCheck::AnotherAlgorithm)
    }
}

/// The fingerprint of the stream `bytes` read with `columns`, or `None` when a batch does not
/// read with them.
fn fingerprint_as(bytes: &[u8], columns: &[Column]) -> Option<String> {
    let reader = StreamReader::try_new(Cursor::new(bytes), None).ok()?;
    let mut accumulator = FingerprintAccumulator::new(columns).ok()?;
    for batch in reader {
        for row in rows(&batch.ok()?, columns).ok()? {
            accumulator.add_row(&row).ok()?;
        }
    }
    Some(accumulator.finish().as_str().to_owned())
}

/// Every reading of the columns of `schema`: one per choice of signed or unsigned for each
/// 128-bit integer.
fn readings(schema: &Schema) -> Result<Vec<Vec<Column>>, StreamUnreadable> {
    let ambiguous = schema
        .fields()
        .iter()
        .map(|field| wide_integers(field.data_type()))
        .sum::<u32>();
    if ambiguous > AMBIGUOUS_MAX {
        return Err(StreamUnreadable);
    }
    (0..1_u32 << ambiguous)
        .map(|choice| {
            let mut choices = Choices(choice);
            schema
                .fields()
                .iter()
                .map(|field| column(field, &mut choices))
                .collect::<Option<Vec<_>>>()
                .ok_or(StreamUnreadable)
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
