//! The instant of a record: RFC 3339 in UTC with microseconds (AUD-3.4); and its period, the UTC
//! day it belongs to (AUD-5.1).

use accipiter_contracts::calendar::{
    FractionDigits, date_text, day_of, parse_utc_microseconds, utc_date_time_text,
};
use accipiter_ports::UtcTimestamp;

/// `instant` as an RFC 3339 date-time in UTC with six digits of fraction, truncated toward the
/// past to the microsecond (AUD-3.4, AUD-3.5).
pub(crate) fn record_time(instant: UtcTimestamp) -> String {
    utc_date_time_text(instant.unix_nanoseconds(), FractionDigits::Microseconds)
}

/// The period of a record at `instant`: its UTC day, `YYYY-MM-DD` (AUD-5.1, AUD-5.2a). It is the
/// day of [`record_time`], which truncates toward the past.
pub(crate) fn period(instant: UtcTimestamp) -> String {
    date_text(day_of(instant.unix_nanoseconds()))
}

/// The instant of a record written by [`record_time`]: `YYYY-MM-DDTHH:MM:SS.ffffffZ`. `None` for
/// any other text.
pub(crate) fn parse_record_time(text: &str) -> Option<UtcTimestamp> {
    parse_utc_microseconds(text).map(UtcTimestamp::from_unix_nanoseconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aud_8_7_the_instant_of_a_record_is_read_back_to_the_microsecond() {
        for nanoseconds in [0, 1_795_867_203_100_000_000, 951_782_400_000_000_000] {
            let text = at(nanoseconds);
            assert_eq!(
                parse_record_time(&text),
                Some(UtcTimestamp::from_unix_nanoseconds(nanoseconds)),
                "{text}"
            );
        }
        for text in [
            "2026-02-30T00:00:00.000000Z",
            "2026-11-28T24:00:00.000000Z",
            "2026-11-28T12:00:03.100000",
            "2026-11-28 12:00:03.100000Z",
            "2026-11-28T12:00:03.1000+0Z",
        ] {
            assert_eq!(parse_record_time(text), None, "{text}");
        }
    }

    fn at(unix_nanoseconds: i128) -> String {
        record_time(UtcTimestamp::from_unix_nanoseconds(unix_nanoseconds))
    }

    #[test]
    fn aud_3_4_the_instant_is_utc_with_microseconds_truncated_toward_the_past() {
        assert_eq!(at(0), "1970-01-01T00:00:00.000000Z");
        assert_eq!(at(1_795_867_203_100_000_999), "2026-11-28T12:00:03.100000Z");
        assert_eq!(at(951_782_400_000_000_999), "2000-02-29T00:00:00.000000Z");
        assert_eq!(at(-1), "1969-12-31T23:59:59.999999Z");
    }

    #[test]
    fn aud_5_1_the_period_is_the_utc_day_of_the_record_time() {
        let period_at = |nanoseconds| period(UtcTimestamp::from_unix_nanoseconds(nanoseconds));
        assert_eq!(period_at(1_795_867_203_100_000_999), "2026-11-28");
        assert_eq!(period_at(1_795_910_399_999_999_999), "2026-11-28");
        assert_eq!(period_at(1_795_910_400_000_000_000), "2026-11-29");
        assert_eq!(period_at(-1), "1969-12-31");
    }
}
