//! An instant written as an RFC 3339 date-time in UTC with microseconds, the form of the
//! instants the request path pins and records (REC-2.7, AUD-3.4).

use accipiter_contracts::calendar::{FractionDigits, utc_date_time_text};

use super::UtcTimestamp;

impl UtcTimestamp {
    /// The instant as `YYYY-MM-DDTHH:MM:SS.ffffffZ`, truncated toward the past to the
    /// microsecond, in the proleptic Gregorian calendar.
    #[must_use]
    pub fn rfc3339_microseconds(self) -> String {
        utc_date_time_text(self.unix_nanoseconds(), FractionDigits::Microseconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(unix_nanoseconds: i128) -> String {
        UtcTimestamp::from_unix_nanoseconds(unix_nanoseconds).rfc3339_microseconds()
    }

    #[test]
    fn rec_2_7_an_instant_is_written_in_utc_with_microseconds() {
        assert_eq!(at(0), "1970-01-01T00:00:00.000000Z");
        assert_eq!(at(1_795_867_203_120_000_999), "2026-11-28T12:00:03.120000Z");
        assert_eq!(at(951_782_400_000_000_999), "2000-02-29T00:00:00.000000Z");
        assert_eq!(at(-1), "1969-12-31T23:59:59.999999Z");
    }
}
