//! Dates, times of day and timestamps written as `contracts/result.md` says, from the integers
//! Arrow keeps them as, in the proleptic Gregorian calendar.

use std::fmt::Write as _;

use arrow::datatypes::TimeUnit;

const MICROSECONDS_PER_SECOND: i64 = 1_000_000;
const SECONDS_PER_DAY: i64 = 86_400;

/// `YYYY-MM-DD` of the day `days` after 1970-01-01.
pub(crate) fn date(days: i32) -> String {
    let (year, month, day) = civil(i64::from(days));
    format!("{year:04}-{month:02}-{day:02}")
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
    let (per_second, digits) = match unit {
        TimeUnit::Second => (1, 0),
        TimeUnit::Millisecond => (1_000, 3),
        TimeUnit::Microsecond => (1_000_000, 6),
        TimeUnit::Nanosecond => (1_000_000_000, 9),
    };
    let seconds = raw.div_euclid(per_second);
    let fraction = raw.rem_euclid(per_second);
    let (year, month, day) = civil(seconds.div_euclid(SECONDS_PER_DAY));
    let in_day = seconds.rem_euclid(SECONDS_PER_DAY);
    let mut text = format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
        in_day / 3600,
        in_day % 3600 / 60,
        in_day % 60
    );
    if digits > 0 {
        let _ = write!(text, ".{fraction:0digits$}");
    }
    if zoned {
        text.push('Z');
    }
    text
}

/// The year, month and day of the day `days` after 1970-01-01 (H. Hinnant, `civil_from_days`).
fn civil(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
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
