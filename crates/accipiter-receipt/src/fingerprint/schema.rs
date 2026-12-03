//! The columns of a result and their schema hash (RCP-3.3b, step 3).

use aws_lc_rs::digest::{Context, SHA256};

use super::FingerprintError;
use super::encoding::length_prefixed;

/// The width of an integer column, in bits (Menura EXE-3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IntegerBits {
    /// 8 bits.
    Eight,
    /// 16 bits.
    Sixteen,
    /// 32 bits.
    ThirtyTwo,
    /// 64 bits.
    SixtyFour,
    /// 128 bits.
    OneHundredTwentyEight,
}

impl IntegerBits {
    const fn count(self) -> u8 {
        match self {
            Self::Eight => 8,
            Self::Sixteen => 16,
            Self::ThirtyTwo => 32,
            Self::SixtyFour => 64,
            Self::OneHundredTwentyEight => 128,
        }
    }
}

/// The width of a float column, in bits (Menura EXE-3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FloatBits {
    /// 32 bits, single precision.
    ThirtyTwo,
    /// 64 bits, double precision.
    SixtyFour,
}

impl FloatBits {
    const fn count(self) -> u8 {
        match self {
            Self::ThirtyTwo => 32,
            Self::SixtyFour => 64,
        }
    }
}

/// The unit of a timestamp column (Menura EXE-3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TimestampPrecision {
    /// Seconds, written `s`.
    Seconds,
    /// Milliseconds, written `ms`.
    Milliseconds,
    /// Microseconds, written `us`.
    Microseconds,
    /// Nanoseconds, written `ns`.
    Nanoseconds,
}

impl TimestampPrecision {
    const fn text(self) -> &'static str {
        match self {
            Self::Seconds => "s",
            Self::Milliseconds => "ms",
            Self::Microseconds => "us",
            Self::Nanoseconds => "ns",
        }
    }
}

/// The logical type of a column, with the parameters `accipiter.result` writes for it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum LogicalType {
    /// `boolean`.
    Boolean,
    /// `integer`, with `bits` and `signed`.
    Integer {
        /// `bits`.
        bits: IntegerBits,
        /// `signed`.
        signed: bool,
    },
    /// `decimal`, with `precision` and `scale`.
    Decimal {
        /// `precision`.
        precision: u8,
        /// `scale`.
        scale: u8,
    },
    /// `float`, with `bits`.
    Float {
        /// `bits`.
        bits: FloatBits,
    },
    /// `text`.
    Text,
    /// `date`.
    Date,
    /// `timestamp`, with `precision` and `with_time_zone`.
    Timestamp {
        /// `precision`.
        precision: TimestampPrecision,
        /// `with_time_zone`.
        with_time_zone: bool,
    },
    /// `time`.
    Time,
    /// `binary`.
    Binary,
    /// `uuid`.
    Uuid,
    /// `interval`.
    Interval,
    /// `list`, with the logical type of its elements.
    List {
        /// `element`.
        element: Box<LogicalType>,
    },
}

impl LogicalType {
    /// The RFC 8785 canonical JSON of the column object of `accipiter.result` without `name` and
    /// `nullable`: members sorted by name, no white space. Every member is an ASCII string, a
    /// small integer, a boolean or a nested type, so the canonical form is written directly.
    #[must_use]
    pub fn canonical_json(&self) -> String {
        match self {
            Self::Boolean => r#"{"type":"boolean"}"#.to_owned(),
            Self::Integer { bits, signed } => {
                format!(
                    r#"{{"bits":{},"signed":{signed},"type":"integer"}}"#,
                    bits.count()
                )
            }
            Self::Decimal { precision, scale } => {
                format!(r#"{{"precision":{precision},"scale":{scale},"type":"decimal"}}"#)
            }
            Self::Float { bits } => format!(r#"{{"bits":{},"type":"float"}}"#, bits.count()),
            Self::Text => r#"{"type":"text"}"#.to_owned(),
            Self::Date => r#"{"type":"date"}"#.to_owned(),
            Self::Timestamp {
                precision,
                with_time_zone,
            } => format!(
                r#"{{"precision":"{}","type":"timestamp","with_time_zone":{with_time_zone}}}"#,
                precision.text()
            ),
            Self::Time => r#"{"type":"time"}"#.to_owned(),
            Self::Binary => r#"{"type":"binary"}"#.to_owned(),
            Self::Uuid => r#"{"type":"uuid"}"#.to_owned(),
            Self::Interval => r#"{"type":"interval"}"#.to_owned(),
            Self::List { element } => {
                format!(
                    r#"{{"element":{},"type":"list"}}"#,
                    element.canonical_json()
                )
            }
        }
    }
}

/// One column of a result: its name, its logical type and whether it accepts null.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Column {
    /// The column name.
    pub name: String,
    /// The logical type, as `accipiter.result` writes it.
    pub logical_type: LogicalType,
    /// Whether the column accepts null.
    pub nullable: bool,
}

/// The schema hash: the SHA-256 of the number of columns, then each column's name, type and
/// nullability (RCP-3.3b, step 3).
pub(super) fn schema_hash(columns: &[Column]) -> Result<[u8; 32], FingerprintError> {
    let count = u32::try_from(columns.len()).map_err(|_| FingerprintError::LengthOverflow)?;
    let mut digest = Context::new(&SHA256);
    digest.update(&count.to_be_bytes());
    let mut buffer = Vec::new();
    for column in columns {
        buffer.clear();
        length_prefixed(&mut buffer, column.name.as_bytes())?;
        length_prefixed(&mut buffer, column.logical_type.canonical_json().as_bytes())?;
        buffer.push(u8::from(column.nullable));
        digest.update(&buffer);
    }
    let mut hash = [0_u8; 32];
    hash.copy_from_slice(digest.finish().as_ref());
    Ok(hash)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rcp_3_3b_type_is_canonical_json_with_sorted_members() {
        let integer = LogicalType::Integer {
            bits: IntegerBits::SixtyFour,
            signed: true,
        };
        assert_eq!(
            integer.canonical_json(),
            r#"{"bits":64,"signed":true,"type":"integer"}"#
        );
        let timestamp = LogicalType::Timestamp {
            precision: TimestampPrecision::Microseconds,
            with_time_zone: false,
        };
        assert_eq!(
            timestamp.canonical_json(),
            r#"{"precision":"us","type":"timestamp","with_time_zone":false}"#
        );
        let list = LogicalType::List {
            element: Box::new(LogicalType::Decimal {
                precision: 18,
                scale: 2,
            }),
        };
        assert_eq!(
            list.canonical_json(),
            r#"{"element":{"precision":18,"scale":2,"type":"decimal"},"type":"list"}"#
        );
        assert_eq!(
            LogicalType::Float {
                bits: FloatBits::ThirtyTwo
            }
            .canonical_json(),
            r#"{"bits":32,"type":"float"}"#
        );
    }

    #[test]
    fn rcp_3_3b_schema_hash_is_count_then_name_type_and_nullability() {
        let column = Column {
            name: "zone".to_owned(),
            logical_type: LogicalType::Text,
            nullable: false,
        };
        let mut expected = Vec::new();
        expected.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 4]);
        expected.extend_from_slice(b"zone");
        expected.extend_from_slice(&[0, 0, 0, 15]);
        expected.extend_from_slice(br#"{"type":"text"}"#);
        expected.push(0);
        let digest = aws_lc_rs::digest::digest(&SHA256, &expected);
        assert_eq!(schema_hash(&[column]).unwrap().as_slice(), digest.as_ref());
    }
}
