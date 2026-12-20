//! The instants and days a reader of the audit log gives: an RFC 3339 date-time, and a UTC day
//! `YYYY-MM-DD` (AUD-8.1a, AUD-8.5a).

use crate::UtcTimestamp;

const NANOSECONDS_PER_SECOND: i128 = 1_000_000_000;
const SECONDS_PER_DAY: i128 = 86_400;

/// A UTC day, as the days since 1970-01-01: the period of AUD-5.1 and the day of AUD-8.5a.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UtcDay(i64);

impl UtcDay {
    /// The day `days` after 1970-01-01.
    #[must_use]
    pub const fn from_days(days: i64) -> Self {
        Self(days)
    }

    /// The day of `instant`.
    #[must_use]
    pub fn of(instant: UtcTimestamp) -> Self {
        let seconds = instant
            .unix_nanoseconds()
            .div_euclid(NANOSECONDS_PER_SECOND);
        Self(i64::try_from(seconds.div_euclid(SECONDS_PER_DAY)).unwrap_or(i64::MAX))
    }

    /// The day written `YYYY-MM-DD`; `None` for any other text or an impossible date.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        let shaped =
            bytes.len() == 10 && bytes.get(4) == Some(&b'-') && bytes.get(7) == Some(&b'-');
        if !shaped {
            return None;
        }
        let field = |from: usize, to: usize| bytes.get(from..to).and_then(number);
        let (year, month, day) = (field(0, 4)?, field(5, 7)?, field(8, 10)?);
        let valid = (1..=12).contains(&month) && (1..=days_in_month(year, month)).contains(&day);
        valid.then(|| Self(i64::try_from(days_from_civil(year, month, day)).unwrap_or(i64::MAX)))
    }

    /// The days since 1970-01-01.
    #[must_use]
    pub const fn days(self) -> i64 {
        self.0
    }

    /// The day `count` days later.
    #[must_use]
    pub const fn plus(self, count: i64) -> Self {
        Self(self.0.saturating_add(count))
    }

    /// The first instant of the day, 00:00:00Z.
    #[must_use]
    pub fn start(self) -> UtcTimestamp {
        UtcTimestamp::from_unix_nanoseconds(
            i128::from(self.0) * SECONDS_PER_DAY * NANOSECONDS_PER_SECOND,
        )
    }

    /// The day as `YYYY-MM-DD`.
    #[must_use]
    pub fn text(self) -> String {
        let (year, month, day) = civil(i128::from(self.0));
        format!("{year:04}-{month:02}-{day:02}")
    }
}

/// The instant of `text`, an RFC 3339 `date-time` (`YYYY-MM-DDTHH:MM:SS`, an optional fraction
/// of up to nine digits, then `Z` or `±HH:MM`); `None` for any other text or an impossible date.
#[must_use]
pub fn parse_instant(text: &str) -> Option<UtcTimestamp> {
    let bytes = text.as_bytes();
    let fixed = [(13, b':'), (16, b':')];
    let shaped = bytes.len() >= 20
        && fixed.iter().all(|(at, byte)| bytes.get(*at) == Some(byte))
        && matches!(bytes.get(10), Some(b'T' | b't'));
    if !shaped {
        return None;
    }
    let day = UtcDay::parse(text.get(0..10)?)?;
    let field = |from: usize, to: usize| bytes.get(from..to).and_then(number);
    let (hour, minute, second) = (field(11, 13)?, field(14, 16)?, field(17, 19)?);
    if hour >= 24 || minute >= 60 || second >= 60 {
        return None;
    }
    let (fraction, rest) = fraction(bytes.get(19..)?)?;
    let offset = offset_seconds(rest)?;
    let seconds =
        i128::from(day.days()) * SECONDS_PER_DAY + hour * 3_600 + minute * 60 + second - offset;
    Some(UtcTimestamp::from_unix_nanoseconds(
        seconds * NANOSECONDS_PER_SECOND + fraction,
    ))
}

/// The nanoseconds of an optional fraction at the start of `bytes`, and what follows it.
fn fraction(bytes: &[u8]) -> Option<(i128, &[u8])> {
    let Some((b'.', rest)) = bytes.split_first() else {
        return Some((0, bytes));
    };
    let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
    if digits == 0 || digits > 9 {
        return None;
    }
    let scale = 10_i128.pow(u32::try_from(9 - digits).ok()?);
    let (digits, rest) = rest.split_at_checked(digits)?;
    Some((number(digits)? * scale, rest))
}

/// The offset `Z` or `±HH:MM`, in seconds east of UTC; `None` for anything else.
fn offset_seconds(bytes: &[u8]) -> Option<i128> {
    match bytes {
        [b'Z' | b'z'] => Some(0),
        [sign @ (b'+' | b'-'), hours @ .., b':', tens, units] if hours.len() == 2 => {
            let (hours, minutes) = (number(hours)?, number(&[*tens, *units])?);
            if hours > 23 || minutes > 59 {
                return None;
            }
            let seconds = hours * 3_600 + minutes * 60;
            Some(if *sign == b'-' { -seconds } else { seconds })
        }
        _ => None,
    }
}

/// The number written by the ASCII digits `digits`.
fn number(digits: &[u8]) -> Option<i128> {
    digits.iter().try_fold(0_i128, |total, byte| {
        byte.is_ascii_digit()
            .then(|| total * 10 + i128::from(byte - b'0'))
    })
}

const fn days_in_month(year: i128, month: i128) -> i128 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The days from 1970-01-01 to the civil date (H. Hinnant, `days_from_civil`).
fn days_from_civil(year: i128, month: i128, day: i128) -> i128 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let shifted_month = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The civil date of `days` since 1970-01-01 (H. Hinnant, `civil_from_days`).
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
    (year_of_era + era * 400 + i128::from(month <= 2), month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aud_8_1a_an_instant_with_any_offset_is_read() {
        let expected = parse_instant("2026-11-28T05:40:00Z").unwrap();
        assert_eq!(expected.unix_nanoseconds(), 1_795_844_400_000_000_000);
        assert_eq!(parse_instant("2026-11-28T01:40:00-04:00"), Some(expected));
        assert_eq!(
            parse_instant("2026-11-28T05:40:00.000001Z")
                .unwrap()
                .unix_nanoseconds(),
            1_795_844_400_000_001_000
        );
        for invalid in [
            "2026-11-28",
            "2026-02-30T00:00:00Z",
            "2026-11-28T24:00:00Z",
            "x",
        ] {
            assert_eq!(parse_instant(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn aud_8_5a_a_day_is_read_and_written() {
        let day = UtcDay::parse("2026-11-28").unwrap();
        assert_eq!(day.text(), "2026-11-28");
        assert_eq!(UtcDay::of(day.start()), day);
        assert_eq!(day.plus(4).text(), "2026-12-02");
        assert_eq!(UtcDay::parse("2026-11-31"), None);
        assert_eq!(UtcDay::parse("2026-1-01"), None);
    }
}
