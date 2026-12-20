//! Generation of request identifiers from the injected clock and randomness (REC-3.1).

use std::fmt;

use accipiter_contracts::RequestId;

use crate::{Clock, Randomness, RandomnessError};

/// Nanoseconds in one millisecond.
const NANOSECONDS_PER_MILLISECOND: i128 = 1_000_000;

/// The largest Unix time in milliseconds the 48 bits of a UUID version 7 hold.
const LARGEST_MILLISECONDS: i128 = (1 << 48) - 1;

/// A request identifier could not be generated.
///
/// Both causes are unexpected internal failures, so the code is `ACC_INTERNAL` (ERR-1.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestIdError {
    /// The randomness failed.
    Randomness(RandomnessError),
    /// The clock is before the Unix epoch or after the last millisecond 48 bits hold.
    ClockOutOfRange,
}

impl RequestIdError {
    /// The code of the registry for this failure.
    #[must_use]
    pub const fn code(self) -> &'static str {
        "ACC_INTERNAL"
    }
}

impl fmt::Display for RequestIdError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Randomness(error) => write!(formatter, "request identifier: {error}"),
            Self::ClockOutOfRange => {
                formatter.write_str("request identifier: the clock is outside the UUID range")
            }
        }
    }
}

impl std::error::Error for RequestIdError {}

/// Generates a request identifier: a UUID version 7 (RFC 9562, section 5.7) whose first 48 bits
/// are the clock's Unix time in milliseconds and whose other bits, except the version and the
/// variant, come from 10 random bytes (REC-3.1).
///
/// With the same clock and the same randomness, the identifier is the same (ENG-4.1).
///
/// # Errors
///
/// [`RequestIdError::Randomness`] when the randomness fails, and
/// [`RequestIdError::ClockOutOfRange`] when the clock is before 1970-01-01T00:00:00Z or after
/// the last millisecond that 48 bits hold.
pub fn generate_request_id<C, R>(clock: &C, randomness: &R) -> Result<RequestId, RequestIdError>
where
    C: Clock + ?Sized,
    R: Randomness + ?Sized,
{
    let milliseconds = clock
        .now_utc()
        .unix_nanoseconds()
        .div_euclid(NANOSECONDS_PER_MILLISECOND);
    if !(0..=LARGEST_MILLISECONDS).contains(&milliseconds) {
        return Err(RequestIdError::ClockOutOfRange);
    }
    let mut random = [0; 10];
    randomness
        .fill(&mut random)
        .map_err(RequestIdError::Randomness)?;
    let mut bytes = [0; 16];
    bytes[..6].copy_from_slice(&milliseconds.to_be_bytes()[10..]);
    bytes[6] = 0x70 | (random[0] & 0x0F);
    bytes[7] = random[1];
    bytes[8] = 0x80 | (random[2] & 0x3F);
    bytes[9..].copy_from_slice(&random[3..]);
    // The bytes carry version 7 and variant 10 by construction, so this never fails; the error
    // is kept typed rather than unwrapped (ENG-3.2).
    RequestId::from_bytes(bytes).map_err(|_| RequestIdError::ClockOutOfRange)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SeededRandomness, TestClock, UtcTimestamp};

    /// 2026-11-22T12:44:56.789123456Z.
    const INSTANT: i128 = 1_795_351_496_789_123_456;
    const MILLISECONDS: u64 = 1_795_351_496_789;

    fn clock(unix_nanoseconds: i128) -> TestClock {
        TestClock::new(UtcTimestamp::from_unix_nanoseconds(unix_nanoseconds))
    }

    fn generate(unix_nanoseconds: i128, seed: u64) -> Result<RequestId, RequestIdError> {
        generate_request_id(&clock(unix_nanoseconds), &SeededRandomness::new(seed))
    }

    #[test]
    fn rec_3_1_same_clock_and_randomness_give_byte_identical_id() {
        let first = generate(INSTANT, 42).unwrap();
        for _ in 0..10 {
            assert_eq!(generate(INSTANT, 42).unwrap().as_bytes(), first.as_bytes());
        }
        let mut random = [0; 10];
        SeededRandomness::new(42).fill(&mut random).unwrap();
        let expected_tail = [
            0x70 | (random[0] & 0x0F),
            random[1],
            0x80 | (random[2] & 0x3F),
        ];
        assert_eq!(first.as_bytes()[6..9], expected_tail);
        assert_eq!(first.as_bytes()[9..], random[3..]);
    }

    #[test]
    fn rec_3_1_id_has_version_seven_variant_ten_and_clock_milliseconds() {
        let identifier = generate(INSTANT, 7).unwrap();
        let bytes = identifier.as_bytes();
        assert_eq!(bytes[6] >> 4, 7);
        assert_eq!(bytes[8] >> 6, 0b10);
        assert_eq!(identifier.unix_milliseconds(), MILLISECONDS);
        assert_eq!(&bytes[..6], &MILLISECONDS.to_be_bytes()[2..]);
        assert_eq!(identifier.to_string().get(14..15), Some("7"));
    }

    #[test]
    fn rec_3_1_same_instant_with_different_randomness_gives_different_ids() {
        let first = generate(INSTANT, 1).unwrap();
        let second = generate(INSTANT, 2).unwrap();
        assert_ne!(first, second);
        assert_eq!(first.unix_milliseconds(), second.unix_milliseconds());
    }

    #[test]
    fn rec_3_1_successive_ids_of_one_randomness_differ() {
        let clock = clock(INSTANT);
        let randomness = SeededRandomness::new(3);
        let first = generate_request_id(&clock, &randomness).unwrap();
        let second = generate_request_id(&clock, &randomness).unwrap();
        assert_ne!(first, second);
    }

    #[test]
    fn rec_3_1_id_round_trips_through_its_text() {
        let identifier = generate(INSTANT, 11).unwrap();
        assert_eq!(RequestId::parse(&identifier.to_string()), Ok(identifier));
    }

    #[test]
    fn rec_3_1_clock_outside_the_48_bit_range_is_an_error() {
        assert_eq!(generate(-1, 5), Err(RequestIdError::ClockOutOfRange));
        let after_range = ((1_i128 << 48) * NANOSECONDS_PER_MILLISECOND) + 1;
        assert_eq!(
            generate(after_range, 5),
            Err(RequestIdError::ClockOutOfRange)
        );
        assert_eq!(generate(0, 5).unwrap().unix_milliseconds(), 0);
        let last = (1_i128 << 48) * NANOSECONDS_PER_MILLISECOND - 1;
        assert_eq!(
            generate(last, 5).unwrap().unix_milliseconds(),
            (1 << 48) - 1
        );
        assert_eq!(RequestIdError::ClockOutOfRange.code(), "ACC_INTERNAL");
    }

    #[test]
    fn rec_3_1_works_through_the_interfaces() {
        let clock: Box<dyn Clock> = Box::new(clock(INSTANT));
        let randomness: Box<dyn Randomness> = Box::new(SeededRandomness::new(9));
        let identifier = generate_request_id(clock.as_ref(), randomness.as_ref()).unwrap();
        assert_eq!(identifier.unix_milliseconds(), MILLISECONDS);
    }
}
