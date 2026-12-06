//! An instant written as an RFC 3339 date-time in UTC with microseconds, the form of the
//! instants the request path pins and records (REC-2.7, AUD-3.4).

use super::UtcTimestamp;

const NANOSECONDS_PER_MICROSECOND: i128 = 1_000;
const MICROSECONDS_PER_SECOND: i128 = 1_000_000;
const SECONDS_PER_DAY: i128 = 86_400;

impl UtcTimestamp {
    /// The instant as `YYYY-MM-DDTHH:MM:SS.ffffffZ`, truncated toward the past to the
    /// microsecond, in the proleptic Gregorian calendar.
    #[must_use]
    pub fn rfc3339_microseconds(self) -> String {
        let microseconds = self
            .unix_nanoseconds()
            .div_euclid(NANOSECONDS_PER_MICROSECOND);
        let seconds = microseconds.div_euclid(MICROSECONDS_PER_SECOND);
        let fraction = microseconds.rem_euclid(MICROSECONDS_PER_SECOND);
        let (year, month, day) = civil(seconds.div_euclid(SECONDS_PER_DAY));
        let time = seconds.rem_euclid(SECONDS_PER_DAY);
        let (hour, minute, second) = (time / 3600, time / 60 % 60, time % 60);
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{fraction:06}Z")
    }
}

/// The civil date of `days` since 1970-01-01.
fn civil(days: i128) -> (i128, i128, i128) {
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
    let year = year_of_era + era * 400 + i128::from(month <= 2);
    (year, month, day)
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
