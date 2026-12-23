//! The one calendar of the workspace: civil dates of the proleptic Gregorian calendar, counted in
//! days since 1970-01-01, and the RFC 3339 texts written and read from them (ENG-4.1).
//!
//! Every crate that writes or reads a date or a date-time uses this module, so that the same
//! instant gives the same text everywhere (audit of 2026-12-14, F-08). The conversions between
//! days and civil dates are those of H. Hinnant, "chrono-Compatible Low-Level Date Algorithms"
//! (`days_from_civil` and `civil_from_days`).

mod date_time;

pub use date_time::{
    DateTime, has_utc_microseconds_form, parse_date_time, parse_instant, parse_utc_microseconds,
};

/// Nanoseconds in one second.
pub const NANOSECONDS_PER_SECOND: i128 = 1_000_000_000;

/// Seconds in one day.
pub const SECONDS_PER_DAY: i128 = 86_400;

/// The digits of the fraction of a second that a written date-time carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FractionDigits {
    /// No fraction: `HH:MM:SS`.
    None,
    /// Three digits: milliseconds.
    Milliseconds,
    /// Six digits: microseconds.
    Microseconds,
    /// Nine digits: nanoseconds.
    Nanoseconds,
}

impl FractionDigits {
    /// The number of digits.
    const fn count(self) -> usize {
        match self {
            Self::None => 0,
            Self::Milliseconds => 3,
            Self::Microseconds => 6,
            Self::Nanoseconds => 9,
        }
    }

    /// The nanoseconds in one unit of the last digit.
    const fn nanoseconds_per_unit(self) -> i128 {
        match self {
            Self::None => NANOSECONDS_PER_SECOND,
            Self::Milliseconds => 1_000_000,
            Self::Microseconds => 1_000,
            Self::Nanoseconds => 1,
        }
    }
}

/// Whether `year` is a leap year of the proleptic Gregorian calendar.
#[must_use]
pub const fn is_leap_year(year: i128) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Whether `year-month-day` is a date of the proleptic Gregorian calendar: a month from 1 to 12
/// and a day that exists in that month of that year.
#[must_use]
pub const fn is_valid_date(year: i128, month: i128, day: i128) -> bool {
    let last_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => return false,
    };
    day >= 1 && day <= last_day
}

/// The days from 1970-01-01 to the civil date `year-month-day`, negative before it. A day past
/// the end of its month counts on into the next month.
#[must_use]
pub const fn days_from_civil(year: i128, month: i128, day: i128) -> i128 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month_index = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The civil date `(year, month, day)` of the day `days` after 1970-01-01.
#[must_use]
pub const fn civil_from_days(days: i128) -> (i128, i128, i128) {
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
    let year = year_of_era + era * 400 + if month <= 2 { 1 } else { 0 };
    (year, month, day)
}

/// The UTC day, in days since 1970-01-01, of the instant `unix_nanoseconds`.
#[must_use]
pub const fn day_of(unix_nanoseconds: i128) -> i128 {
    unix_nanoseconds
        .div_euclid(NANOSECONDS_PER_SECOND)
        .div_euclid(SECONDS_PER_DAY)
}

/// `YYYY-MM-DD` of the day `days` after 1970-01-01.
#[must_use]
pub fn date_text(days: i128) -> String {
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}")
}

/// `YYYY-MM-DDTHH:MM:SS`, then `.` and the digits of `fraction` when it has any, of the instant
/// `unix_nanoseconds`, in UTC and without an offset, truncated toward the past.
#[must_use]
pub fn date_time_text(unix_nanoseconds: i128, fraction: FractionDigits) -> String {
    let seconds = unix_nanoseconds.div_euclid(NANOSECONDS_PER_SECOND);
    let in_day = seconds.rem_euclid(SECONDS_PER_DAY);
    let (hour, minute, second) = (in_day / 3600, in_day / 60 % 60, in_day % 60);
    let date = date_text(seconds.div_euclid(SECONDS_PER_DAY));
    let text = format!("{date}T{hour:02}:{minute:02}:{second:02}");
    match fraction.count() {
        0 => text,
        digits => {
            let units = unix_nanoseconds.rem_euclid(NANOSECONDS_PER_SECOND)
                / fraction.nanoseconds_per_unit();
            format!("{text}.{units:0digits$}")
        }
    }
}

/// [`date_time_text`] followed by `Z`: the instant as an RFC 3339 date-time in UTC.
#[must_use]
pub fn utc_date_time_text(unix_nanoseconds: i128, fraction: FractionDigits) -> String {
    let mut text = date_time_text(unix_nanoseconds, fraction);
    text.push('Z');
    text
}

/// The days since 1970-01-01 of the date `YYYY-MM-DD` written with ASCII digits; `None` for any
/// other text or a date that does not exist.
#[must_use]
pub fn parse_date(text: &str) -> Option<i128> {
    date_days(text.as_bytes())
}

/// [`parse_date`] of bytes.
fn date_days(date: &[u8]) -> Option<i128> {
    let [y0, y1, y2, y3, b'-', m0, m1, b'-', d0, d1] = *date else {
        return None;
    };
    let year = number(&[y0, y1, y2, y3])?;
    let (month, day) = (number(&[m0, m1])?, number(&[d0, d1])?);
    is_valid_date(year, month, day).then(|| days_from_civil(year, month, day))
}

/// The value of a non-empty run of ASCII digits; `None` if it is empty or any byte is not one.
fn number(digits: &[u8]) -> Option<i128> {
    if digits.is_empty() {
        return None;
    }
    digits.iter().try_fold(0_i128, |total, byte| {
        byte.is_ascii_digit()
            .then(|| total * 10 + i128::from(byte - b'0'))
    })
}

#[cfg(test)]
mod tests;
