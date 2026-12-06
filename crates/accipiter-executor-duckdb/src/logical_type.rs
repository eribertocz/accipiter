//! The logical types of a Menura plan (Menura CAT-4.1), as its parameters and its
//! `result_schema` carry them.

use serde::{Deserialize, Serialize};

/// The unit of a `timestamp` (Menura EXE-3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimestampPrecision {
    /// `s`: seconds.
    #[serde(rename = "s")]
    Seconds,
    /// `ms`: milliseconds.
    #[serde(rename = "ms")]
    Milliseconds,
    /// `us`: microseconds.
    #[serde(rename = "us")]
    Microseconds,
    /// `ns`: nanoseconds.
    #[serde(rename = "ns")]
    Nanoseconds,
}

/// A logical type of Menura.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LogicalType {
    /// `boolean`.
    Boolean,
    /// `integer` of `bits` bits, signed or not.
    Integer {
        /// 8, 16, 32, 64 or 128.
        bits: u8,
        /// Whether it is signed.
        signed: bool,
    },
    /// `decimal(precision, scale)`.
    Decimal {
        /// The number of digits, 1 to 38.
        precision: u8,
        /// The digits after the point.
        scale: u8,
    },
    /// `float` of 32 or 64 bits.
    Float {
        /// 32 or 64.
        bits: u8,
    },
    /// `text`.
    Text,
    /// `binary`.
    Binary,
    /// `uuid`.
    Uuid,
    /// `date`.
    Date,
    /// `time`.
    Time,
    /// `timestamp`, with or without a time zone.
    Timestamp {
        /// Its unit.
        precision: TimestampPrecision,
        /// Whether it is an instant in UTC.
        with_time_zone: bool,
    },
    /// `interval`.
    Interval,
    /// `list<element>`.
    List {
        /// The type of its elements.
        element: Box<LogicalType>,
    },
    /// `unsupported`: a column type Menura does not read.
    Unsupported,
}
