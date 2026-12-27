//! Dates, times of day and timestamps written as `contracts/result.md` says, from the integers
//! Arrow keeps them as, in the proleptic Gregorian calendar.

use accipiter_contracts::calendar::{FractionDigits, date_text, date_time_text};
use arrow::datatypes::TimeUnit;

const MICROSECONDS_PER_SECOND: i64 = 1_000_000;

/// `YYYY-MM-DD` of the day `days` after 1970-01-01.
pub(crate) fn date(days: i32) -> String {
    date_text(i128::from(days))
}

/// `HH:MM:SS.ffffff` of `microseconds` after midnight.
pub(crate) fn time_of_day(microseconds: i64) -> String {
    let seconds = microseconds.div_euclid(MICROSECONDS_PER_SECOND);
    let fraction = microseconds.rem_euclid(MICROSECONDS_PER_SECOND);
    format!(
        "{:02}:{:02}:{:02}.{fraction:06}",
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}

/// RFC 3339 of `raw` units of `unit` after 1970-01-01T00:00:00 UTC, with 0, 3, 6 or 9 fraction
/// digits for `s`, `ms`, `us` and `ns`, and `Z` when `zoned`.
pub(crate) fn timestamp(raw: i64, unit: TimeUnit, zoned: bool) -> String {
    let (nanoseconds_per_unit, fraction) = match unit {
        TimeUnit::Second => (1_000_000_000, FractionDigits::None),
        TimeUnit::Millisecond => (1_000_000, FractionDigits::Milliseconds),
        TimeUnit::Microsecond => (1_000, FractionDigits::Microseconds),
        TimeUnit::Nanosecond => (1, FractionDigits::Nanoseconds),
    };
    let mut text = date_time_text(i128::from(raw) * nanoseconds_per_unit, fraction);
    if zoned {
        text.push('Z');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_3_9_dates_times_and_timestamps_are_written_as_the_contract_says() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(-1), "1969-12-31");
        assert_eq!(date(20_454), "2026-01-01");
        assert_eq!(date(11_016), "2000-02-29");
        assert_eq!(time_of_day(45_296_000_007), "12:34:56.000007");
        assert_eq!(
            timestamp(1_795_867_203_120, TimeUnit::Millisecond, true),
            "2026-11-28T12:00:03.120Z"
        );
        assert_eq!(
            timestamp(-1, TimeUnit::Second, false),
            "1969-12-31T23:59:59"
        );
        assert_eq!(
            timestamp(5, TimeUnit::Nanosecond, true),
            "1970-01-01T00:00:00.000000005Z"
        );
    }
}
