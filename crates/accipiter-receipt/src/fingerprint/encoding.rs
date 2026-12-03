//! The values of a row and their canonical encoding (the table of RCP-3.3).
//!
//! Every multi-byte field is in network order (big-endian); signed values are two's complement;
//! counts and lengths are 4 unsigned bytes and a length counts bytes.

use super::FingerprintError;

/// The value of an `integer` column of 8 to 64 bits, signed or unsigned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Integer(i128);

macro_rules! integer_from {
    ($($source:ty),*) => {
        $(
            impl From<$source> for Integer {
                fn from(value: $source) -> Self {
                    Self(i128::from(value))
                }
            }
        )*
    };
}

integer_from!(i8, i16, i32, i64, u8, u16, u32, u64);

/// The value of an `integer` column of 128 bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Integer128 {
    /// A signed 128-bit value.
    Signed(i128),
    /// An unsigned 128-bit value.
    Unsigned(u128),
}

/// The value of a `decimal(p,s)` column: its scale and its unscaled value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Decimal {
    /// The scale `s`: the number of digits after the point.
    pub scale: u8,
    /// The value multiplied by 10^`scale`.
    pub unscaled: i128,
}

/// The value of an `interval` column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Interval {
    /// Months.
    pub months: i32,
    /// Days.
    pub days: i32,
    /// Nanoseconds.
    pub nanoseconds: i64,
}

/// One value of a row, typed with the logical types of the encoding table (RCP-3.3).
///
/// `Debug` is derived for tests and must never reach a log: a value is data (ENG-3.10).
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// Null, of any type.
    Null,
    /// `boolean`.
    Boolean(bool),
    /// `integer` of 8 to 64 bits.
    Integer(Integer),
    /// `integer` of 128 bits.
    Integer128(Integer128),
    /// `decimal(p,s)`.
    Decimal(Decimal),
    /// `float` of 64 bits, or of 32 bits widened exactly with `f64::from`.
    Float(f64),
    /// `text`.
    Text(String),
    /// `date`: days since 1970-01-01.
    Date(i32),
    /// `timestamp(p)` with time zone: the value in the unit `p` since 1970-01-01 UTC.
    TimestampWithTimeZone(i64),
    /// `timestamp(p)` without time zone: the value in the unit `p`.
    TimestampWithoutTimeZone(i64),
    /// `time`: microseconds since midnight.
    Time(i64),
    /// `binary`.
    Binary(Vec<u8>),
    /// `uuid`: its 16 bytes.
    Uuid([u8; 16]),
    /// `interval`.
    Interval(Interval),
    /// `list<T>`: its elements, each a value of `T` or null.
    List(Vec<Value>),
}

/// The bit pattern every NaN is encoded as.
const CANONICAL_NAN: u64 = 0x7FF8_0000_0000_0000;

/// The sign bit of a double.
const SIGN_BIT: u64 = 0x8000_0000_0000_0000;

/// Appends a 4-byte unsigned length and then `data`.
pub(super) fn length_prefixed(buffer: &mut Vec<u8>, data: &[u8]) -> Result<(), FingerprintError> {
    count(buffer, data.len())?;
    buffer.extend_from_slice(data);
    Ok(())
}

fn count(buffer: &mut Vec<u8>, length: usize) -> Result<(), FingerprintError> {
    let length = u32::try_from(length).map_err(|_| FingerprintError::LengthOverflow)?;
    buffer.extend_from_slice(&length.to_be_bytes());
    Ok(())
}

fn float_bits(number: f64) -> u64 {
    if number.is_nan() {
        CANONICAL_NAN
    } else if number.to_bits() & !SIGN_BIT == 0 {
        // `-0.0` is encoded as `+0.0`.
        0
    } else {
        number.to_bits()
    }
}

fn integer128(buffer: &mut Vec<u8>, value: Integer128) {
    match value {
        Integer128::Signed(number) => {
            let extension = if number < 0 { [0xFF; 16] } else { [0; 16] };
            buffer.extend_from_slice(&extension);
            buffer.extend_from_slice(&number.to_be_bytes());
        }
        Integer128::Unsigned(number) => {
            buffer.extend_from_slice(&[0; 16]);
            buffer.extend_from_slice(&number.to_be_bytes());
        }
    }
}

/// Appends the canonical encoding of one value.
pub(super) fn encode_value(buffer: &mut Vec<u8>, value: &Value) -> Result<(), FingerprintError> {
    match value {
        Value::Null => buffer.push(0x00),
        Value::Boolean(flag) => buffer.extend_from_slice(&[0x01, u8::from(*flag)]),
        Value::Integer(Integer(number)) => {
            buffer.push(0x02);
            buffer.extend_from_slice(&number.to_be_bytes());
        }
        Value::Integer128(number) => {
            buffer.push(0x02);
            integer128(buffer, *number);
        }
        Value::Decimal(decimal) => {
            buffer.extend_from_slice(&[0x03, decimal.scale]);
            buffer.extend_from_slice(&decimal.unscaled.to_be_bytes());
        }
        Value::Float(number) => {
            buffer.push(0x04);
            buffer.extend_from_slice(&float_bits(*number).to_be_bytes());
        }
        Value::Text(text) => {
            buffer.push(0x05);
            length_prefixed(buffer, text.as_bytes())?;
        }
        Value::Date(days) => tagged(buffer, 0x06, &days.to_be_bytes()),
        Value::TimestampWithTimeZone(instant) => tagged(buffer, 0x07, &instant.to_be_bytes()),
        Value::TimestampWithoutTimeZone(instant) => tagged(buffer, 0x08, &instant.to_be_bytes()),
        Value::Time(microseconds) => tagged(buffer, 0x09, &microseconds.to_be_bytes()),
        Value::Binary(bytes) => {
            buffer.push(0x0A);
            length_prefixed(buffer, bytes)?;
        }
        Value::Uuid(bytes) => tagged(buffer, 0x0B, bytes),
        Value::Interval(interval) => {
            buffer.push(0x0C);
            buffer.extend_from_slice(&interval.months.to_be_bytes());
            buffer.extend_from_slice(&interval.days.to_be_bytes());
            buffer.extend_from_slice(&interval.nanoseconds.to_be_bytes());
        }
        Value::List(elements) => {
            buffer.push(0x0D);
            count(buffer, elements.len())?;
            for element in elements {
                encode_value(buffer, element)?;
            }
        }
    }
    Ok(())
}

fn tagged(buffer: &mut Vec<u8>, tag: u8, bytes: &[u8]) {
    buffer.push(tag);
    buffer.extend_from_slice(bytes);
}

/// The canonical encoding of a row: the concatenation of its values in column order.
pub(super) fn encode_row(row: &[Value]) -> Result<Vec<u8>, FingerprintError> {
    let mut buffer = Vec::new();
    for value in row {
        encode_value(&mut buffer, value)?;
    }
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(value: &Value) -> Vec<u8> {
        encode_row(std::slice::from_ref(value)).unwrap()
    }

    fn with_tag(tag: u8, bytes: &[u8]) -> Vec<u8> {
        let mut expected = vec![tag];
        expected.extend_from_slice(bytes);
        expected
    }

    #[test]
    fn rcp_3_3b_null_is_tag_zero() {
        assert_eq!(encoded(&Value::Null), [0x00]);
    }

    #[test]
    fn rcp_3_3b_boolean_is_one_then_zero_or_one() {
        assert_eq!(encoded(&Value::Boolean(true)), [0x01, 0x01]);
        assert_eq!(encoded(&Value::Boolean(false)), [0x01, 0x00]);
    }

    #[test]
    fn rcp_3_3b_integer_up_to_64_bits_takes_16_signed_bytes() {
        assert_eq!(
            encoded(&Value::Integer(Integer::from(-1_i8))),
            with_tag(0x02, &[0xFF; 16])
        );
        let mut maximum = [0_u8; 16];
        maximum[8..].fill(0xFF);
        assert_eq!(
            encoded(&Value::Integer(Integer::from(u64::MAX))),
            with_tag(0x02, &maximum)
        );
    }

    #[test]
    fn rcp_3_3b_integer_of_128_bits_takes_32_signed_bytes() {
        let mut minimum = [0xFF_u8; 32];
        minimum[16] = 0x80;
        minimum[17..].fill(0);
        assert_eq!(
            encoded(&Value::Integer128(Integer128::Signed(i128::MIN))),
            with_tag(0x02, &minimum)
        );
        let mut maximum = [0xFF_u8; 32];
        maximum[..16].fill(0);
        assert_eq!(
            encoded(&Value::Integer128(Integer128::Unsigned(u128::MAX))),
            with_tag(0x02, &maximum)
        );
    }

    #[test]
    fn rcp_3_3b_decimal_is_scale_then_unscaled_value() {
        let mut expected = vec![0x03, 0x02];
        expected.extend_from_slice(&[0xFF; 15]);
        expected.push(0xFB);
        assert_eq!(
            encoded(&Value::Decimal(Decimal {
                scale: 2,
                unscaled: -5
            })),
            expected
        );
    }

    #[test]
    fn rcp_3_3b_float_is_a_big_endian_double() {
        assert_eq!(
            encoded(&Value::Float(1.0)),
            with_tag(0x04, &[0x3F, 0xF0, 0, 0, 0, 0, 0, 0])
        );
    }

    #[test]
    fn rcp_3_3b_every_nan_is_the_canonical_nan() {
        let canonical = with_tag(0x04, &[0x7F, 0xF8, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            encoded(&Value::Float(f64::from_bits(0xFFF0_0000_0000_0123))),
            canonical
        );
        assert_eq!(
            encoded(&Value::Float(f64::from(f32::from_bits(0xFFC0_0001)))),
            canonical
        );
    }

    #[test]
    fn rcp_3_3b_negative_zero_is_positive_zero() {
        assert_eq!(encoded(&Value::Float(-0.0)), with_tag(0x04, &[0; 8]));
    }

    #[test]
    fn rcp_3_3b_float_of_32_bits_is_widened_exactly() {
        let widened = f64::from(0.1_f32);
        assert_eq!(
            encoded(&Value::Float(widened)),
            with_tag(0x04, &widened.to_be_bytes())
        );
        assert_ne!(encoded(&Value::Float(widened)), encoded(&Value::Float(0.1)));
    }

    #[test]
    fn rcp_3_3b_text_is_a_byte_length_then_utf8() {
        assert_eq!(
            encoded(&Value::Text("é".to_owned())),
            [0x05, 0, 0, 0, 2, 0xC3, 0xA9]
        );
    }

    #[test]
    fn rcp_3_3b_date_is_four_signed_bytes() {
        assert_eq!(encoded(&Value::Date(-1)), [0x06, 0xFF, 0xFF, 0xFF, 0xFF]);
    }

    #[test]
    fn rcp_3_3b_timestamps_are_eight_signed_bytes_with_their_own_tag() {
        assert_eq!(
            encoded(&Value::TimestampWithTimeZone(1)),
            [0x07, 0, 0, 0, 0, 0, 0, 0, 1]
        );
        assert_eq!(
            encoded(&Value::TimestampWithoutTimeZone(-1)),
            with_tag(0x08, &[0xFF; 8])
        );
    }

    #[test]
    fn rcp_3_3b_time_is_eight_signed_bytes_of_microseconds() {
        assert_eq!(encoded(&Value::Time(256)), [0x09, 0, 0, 0, 0, 0, 0, 1, 0]);
    }

    #[test]
    fn rcp_3_3b_binary_is_a_length_then_the_bytes() {
        assert_eq!(
            encoded(&Value::Binary(vec![0x00, 0xFF])),
            [0x0A, 0, 0, 0, 2, 0x00, 0xFF]
        );
    }

    #[test]
    fn rcp_3_3b_uuid_is_its_sixteen_bytes() {
        let mut bytes = [0_u8; 16];
        bytes[15] = 1;
        assert_eq!(encoded(&Value::Uuid(bytes)), with_tag(0x0B, &bytes));
    }

    #[test]
    fn rcp_3_3b_interval_is_months_days_nanoseconds() {
        let interval = Interval {
            months: 1,
            days: -1,
            nanoseconds: 2,
        };
        let expected = [
            0x0C, 0, 0, 0, 1, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0, 2,
        ];
        assert_eq!(encoded(&Value::Interval(interval)), expected);
    }

    #[test]
    fn rcp_3_3b_list_is_a_count_then_each_element() {
        let list = Value::List(vec![Value::Boolean(true), Value::Null]);
        assert_eq!(encoded(&list), [0x0D, 0, 0, 0, 2, 0x01, 0x01, 0x00]);
    }

    #[test]
    fn rcp_3_3b_row_is_the_concatenation_of_its_values() {
        let row = [Value::Boolean(true), Value::Null, Value::Date(0)];
        assert_eq!(
            encode_row(&row).unwrap(),
            [0x01, 0x01, 0x00, 0x06, 0, 0, 0, 0]
        );
    }
}
