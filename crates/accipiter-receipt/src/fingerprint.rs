//! The result fingerprint `acc-fp2` (RCP-3).
//!
//! A [`FingerprintAccumulator`] is created from the columns of a result, takes its rows one at a
//! time while they pass, and ends with the `acc-fp2:…` text. It depends on the columns (name,
//! logical type, nullability) and on the multiset of rows, never on their order or on how they
//! were split into batches (RCP-3.1). It keeps only the 1024 lanes of the `LtHash32` sum, the row
//! count and the schema hash, so its memory does not grow with the result (RCP-3.2).
//!
//! The fingerprint is guaranteed equal only **within the same engine and version** (RCP-3.6):
//! two engines may give different values for the same question, and so different fingerprints.
//! The receipt states the engine and its version.

mod encoding;
mod lthash;
mod schema;

use std::fmt;

use accipiter_contracts::codes::ErrorCode;
use aws_lc_rs::digest::{Context, SHA256};

pub use encoding::{Decimal, Integer, Integer128, Interval, Value};
use lthash::LtHash32;
pub use schema::{Column, FloatBits, IntegerBits, LogicalType, TimestampPrecision};

/// The prefix that names the version of the algorithm.
pub(crate) const PREFIX: &str = "acc-fp2:";

/// A failure while computing a fingerprint. Each is unexpected: the executors never deliver a
/// value this large nor this many rows, so every one is [`ErrorCode::Internal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FingerprintError {
    /// A name, a text, a binary value, a list or the column list is longer than a 4-byte
    /// length can state.
    LengthOverflow,
    /// The row count no longer fits in 8 bytes.
    RowCountOverflow,
    /// `aws-lc-rs` refused the key stream of an element.
    ElementHash,
}

impl FingerprintError {
    /// The code of the registry for this failure.
    #[must_use]
    pub const fn code(self) -> ErrorCode {
        ErrorCode::Internal
    }
}

impl fmt::Display for FingerprintError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::LengthOverflow => "a length of the fingerprint encoding does not fit in 4 bytes",
            Self::RowCountOverflow => "the row count of the fingerprint does not fit in 8 bytes",
            Self::ElementHash => "the element hash of the fingerprint failed",
        })
    }
}

impl std::error::Error for FingerprintError {}

/// A result fingerprint: `acc-fp2:` and 64 lower-case hexadecimal digits.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ResultFingerprint(String);

impl ResultFingerprint {
    /// The fingerprint written `text`: `acc-fp2:` and 64 lower-case hexadecimal digits, or
    /// `None` for any other text.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.strip_prefix(PREFIX)?;
        let well_formed = digits.len() == 64
            && digits
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        well_formed.then(|| Self(text.to_owned()))
    }

    /// The text of the fingerprint.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ResultFingerprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Computes the fingerprint of a result while its rows pass, in constant memory (RCP-3.2).
///
/// Equality of fingerprints is guaranteed only within the same engine and version (RCP-3.6).
pub struct FingerprintAccumulator {
    schema_hash: [u8; 32],
    row_count: u64,
    sum: LtHash32,
}

impl FingerprintAccumulator {
    /// Starts the fingerprint of a result with these columns, in order.
    ///
    /// # Errors
    ///
    /// [`FingerprintError::LengthOverflow`] if a name or the column list is too long to encode.
    pub fn new(columns: &[Column]) -> Result<Self, FingerprintError> {
        Ok(Self {
            schema_hash: schema::schema_hash(columns)?,
            row_count: 0,
            sum: LtHash32::empty(),
        })
    }

    /// Adds one row: its values in column order. The row is encoded, hashed, added to the sum
    /// and dropped.
    ///
    /// # Errors
    ///
    /// [`FingerprintError::LengthOverflow`] if a value is too long to encode,
    /// [`FingerprintError::RowCountOverflow`] past 2^64 − 1 rows, and
    /// [`FingerprintError::ElementHash`] if the element hash fails.
    pub fn add_row(&mut self, row: &[Value]) -> Result<(), FingerprintError> {
        let row_count = self
            .row_count
            .checked_add(1)
            .ok_or(FingerprintError::RowCountOverflow)?;
        self.sum.add(&encoding::encode_row(row)?)?;
        self.row_count = row_count;
        Ok(())
    }

    /// The fingerprint of the rows added so far: `acc-fp2:` and the lower-case hexadecimal of the
    /// SHA-256 of the schema hash, the row count (RCP-3.3a) and the sum.
    #[must_use]
    pub fn finish(&self) -> ResultFingerprint {
        let mut digest = Context::new(&SHA256);
        digest.update(&self.schema_hash);
        digest.update(&self.row_count.to_be_bytes());
        digest.update(&self.sum.to_bytes());
        let mut text = String::with_capacity(PREFIX.len() + 64);
        text.push_str(PREFIX);
        for byte in digest.finish().as_ref() {
            text.push(hexadecimal_digit(byte >> 4));
            text.push(hexadecimal_digit(byte & 0x0F));
        }
        ResultFingerprint(text)
    }
}

fn hexadecimal_digit(nibble: u8) -> char {
    let digits = b"0123456789abcdef";
    digits
        .get(usize::from(nibble & 0x0F))
        .map_or('0', |digit| char::from(*digit))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rcp_3_3_the_fingerprint_is_the_sha_256_of_schema_hash_row_count_and_lthash32_sum() {
        let columns = [Column {
            name: "zone".to_owned(),
            logical_type: LogicalType::Text,
            nullable: false,
        }];
        let north = [Value::Text("north".to_owned())];
        let south = [Value::Text("south".to_owned())];
        let mut forward = FingerprintAccumulator::new(&columns).unwrap();
        forward.add_row(&north).unwrap();
        forward.add_row(&south).unwrap();
        let mut backward = FingerprintAccumulator::new(&columns).unwrap();
        backward.add_row(&south).unwrap();
        backward.add_row(&north).unwrap();
        assert_eq!(
            forward.finish(),
            backward.finish(),
            "row order does not count"
        );
        let mut sum = LtHash32::empty();
        sum.add(&encoding::encode_row(&south).unwrap()).unwrap();
        sum.add(&encoding::encode_row(&north).unwrap()).unwrap();
        let mut digest = Context::new(&SHA256);
        digest.update(&schema::schema_hash(&columns).unwrap());
        digest.update(&2_u64.to_be_bytes());
        digest.update(&sum.to_bytes());
        let mut expected = String::from("acc-fp2:");
        for byte in digest.finish().as_ref() {
            expected.push(hexadecimal_digit(byte >> 4));
            expected.push(hexadecimal_digit(byte & 0x0F));
        }
        assert_eq!(forward.finish().as_str(), expected);
    }

    #[test]
    fn rcp_3_3a_row_count_enters_the_fingerprint() {
        // 2^32 copies of one row bring every lane back to its value without them (RCP-3.3a);
        // the row count still tells the two results apart.
        let accumulator = FingerprintAccumulator::new(&[]).unwrap();
        let wrapped = FingerprintAccumulator {
            row_count: 1 << 32,
            ..FingerprintAccumulator::new(&[]).unwrap()
        };
        assert!(accumulator.sum == wrapped.sum);
        assert_ne!(accumulator.finish(), wrapped.finish());
    }

    #[test]
    fn rcp_3_1_a_fingerprint_reads_back_from_its_text() {
        let fingerprint = FingerprintAccumulator::new(&[]).unwrap().finish();
        assert_eq!(
            ResultFingerprint::parse(fingerprint.as_str()),
            Some(fingerprint)
        );
        assert_eq!(ResultFingerprint::parse("acc-fp2:00"), None);
        assert_eq!(
            ResultFingerprint::parse(&format!("acc-fp1:{}", "0".repeat(64))),
            None
        );
    }

    #[test]
    fn rcp_3_3b_failures_are_internal() {
        assert_eq!(FingerprintError::LengthOverflow.code(), ErrorCode::Internal);
        assert_eq!(
            FingerprintError::RowCountOverflow.code(),
            ErrorCode::Internal
        );
        assert_eq!(FingerprintError::ElementHash.code(), ErrorCode::Internal);
    }

    #[test]
    fn rcp_3_3b_rows_past_the_row_count_maximum_fail() {
        let mut accumulator = FingerprintAccumulator::new(&[]).unwrap();
        accumulator.row_count = u64::MAX;
        assert_eq!(
            accumulator.add_row(&[]),
            Err(FingerprintError::RowCountOverflow)
        );
    }
}
