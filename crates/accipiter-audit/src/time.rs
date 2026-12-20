//! The instant of a record: RFC 3339 in UTC with microseconds (AUD-3.4); and its period, the UTC
//! day it belongs to (AUD-5.1).

use accipiter_ports::UtcTimestamp;

const NANOSECONDS_PER_MICROSECOND: i128 = 1_000;
const MICROSECONDS_PER_SECOND: i128 = 1_000_000;
const SECONDS_PER_DAY: i128 = 86_400;

/// The civil date of `days` since 1970-01-01, in the proleptic Gregorian calendar.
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

/// `instant` as an RFC 3339 date-time in UTC with six digits of fraction, truncated toward the
/// past to the microsecond (AUD-3.4, AUD-3.5).
pub(crate) fn record_time(instant: UtcTimestamp) -> String {
    let microseconds = instant
        .unix_nanoseconds()
        .div_euclid(NANOSECONDS_PER_MICROSECOND);
    let seconds = microseconds.div_euclid(MICROSECONDS_PER_SECOND);
    let fraction = microseconds.rem_euclid(MICROSECONDS_PER_SECOND);
    let (year, month, day) = civil(seconds.div_euclid(SECONDS_PER_DAY));
    let time = seconds.rem_euclid(SECONDS_PER_DAY);
    let (hour, minute, second) = (time / 3600, time / 60 % 60, time % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{fraction:06}Z")
}

/// The period of a record at `instant`: its UTC day, `YYYY-MM-DD` (AUD-5.1, AUD-5.2a). It is the
/// day of [`record_time`], which truncates toward the past.
pub(crate) fn period(instant: UtcTimestamp) -> String {
    let seconds = instant
        .unix_nanoseconds()
        .div_euclid(NANOSECONDS_PER_MICROSECOND * MICROSECONDS_PER_SECOND);
    let (year, month, day) = civil(seconds.div_euclid(SECONDS_PER_DAY));
    format!("{year:04}-{month:02}-{day:02}")
}

/// The days since 1970-01-01 of a civil date, in the proleptic Gregorian calendar: the inverse
/// of [`civil`].
fn days_from_civil(year: i128, month: i128, day: i128) -> i128 {
    let year = year - i128::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month_index = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The decimal number of `text`, made of ASCII digits only.
fn number(text: &str) -> Option<i128> {
    if text.is_empty() || !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// The instant of a record written by [`record_time`]: `YYYY-MM-DDTHH:MM:SS.ffffffZ`. `None` for
/// any other text.
pub(crate) fn parse_record_time(text: &str) -> Option<UtcTimestamp> {
    let bytes = text.as_bytes();
    let separators = [
        (4, b'-'),
        (7, b'-'),
        (10, b'T'),
        (13, b':'),
        (16, b':'),
        (19, b'.'),
    ];
    if bytes.len() != 27
        || bytes.get(26) != Some(&b'Z')
        || separators
            .iter()
            .any(|(index, separator)| bytes.get(*index) != Some(separator))
    {
        return None;
    }
    let field = |range: std::ops::Range<usize>| text.get(range).and_then(number);
    let (year, month, day) = (field(0..4)?, field(5..7)?, field(8..10)?);
    let (hour, minute, second) = (field(11..13)?, field(14..16)?, field(17..19)?);
    let fraction = field(20..26)?;
    let days = days_from_civil(year, month, day);
    if civil(days) != (year, month, day) || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let seconds = days * SECONDS_PER_DAY + hour * 3600 + minute * 60 + second;
    let microseconds = seconds * MICROSECONDS_PER_SECOND + fraction;
    Some(UtcTimestamp::from_unix_nanoseconds(
        microseconds * NANOSECONDS_PER_MICROSECOND,
    ))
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
