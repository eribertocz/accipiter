//! Reading the `date-time` of RFC 3339, section 5.6, with the ranges of section 5.7:
//!
//! ```text
//! date-time = full-date ("T" / "t") partial-time time-offset
//! full-date = 4DIGIT "-" 2DIGIT "-" 2DIGIT
//! partial-time = 2DIGIT ":" 2DIGIT ":" 2DIGIT ["." 1*DIGIT]
//! time-offset = "Z" / "z" / ("+" / "-") 2DIGIT ":" 2DIGIT
//! ```
//!
//! The day exists in its month and year, hours are 00 to 23, minutes 00 to 59, seconds 00 to 60,
//! and the hours and minutes of an offset 00 to 23 and 00 to 59.

use super::{NANOSECONDS_PER_SECOND, SECONDS_PER_DAY, date_days, number};

/// The digits of nanoseconds in a fraction of a second.
const NANOSECOND_DIGITS: usize = 9;

/// The length of `YYYY-MM-DDTHH:MM:SS.ffffffZ`.
const UTC_MICROSECONDS_LENGTH: usize = 27;

/// An RFC 3339 date-time, read by [`parse_date_time`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateTime<'text> {
    days: i128,
    hour: i128,
    minute: i128,
    second: i128,
    fraction: &'text [u8],
    offset_seconds: i128,
}

impl DateTime<'_> {
    /// Whether the second is 60, a leap second.
    #[must_use]
    pub const fn is_leap_second(&self) -> bool {
        self.second == 60
    }

    /// The number of digits of the fraction of a second; 0 without a fraction.
    #[must_use]
    pub const fn fraction_digits(&self) -> usize {
        self.fraction.len()
    }

    /// The instant, in nanoseconds since 1970-01-01T00:00:00Z. A fraction finer than the
    /// nanosecond is truncated, and a leap second counts as the first second of the next minute.
    #[must_use]
    pub fn unix_nanoseconds(&self) -> i128 {
        let seconds =
            self.days * SECONDS_PER_DAY + self.hour * 3_600 + self.minute * 60 + self.second
                - self.offset_seconds;
        let kept = self
            .fraction
            .get(..NANOSECOND_DIGITS)
            .unwrap_or(self.fraction);
        let scale = 10_i128.pow(u32::try_from(NANOSECOND_DIGITS - kept.len()).unwrap_or(0));
        let nanoseconds = number(kept).map_or(0, |value| value * scale);
        seconds * NANOSECONDS_PER_SECOND + nanoseconds
    }
}

/// The date-time `text`; `None` when it is not an RFC 3339 `date-time` within its ranges.
#[must_use]
pub fn parse_date_time(text: &str) -> Option<DateTime<'_>> {
    let (date, rest) = text.as_bytes().split_at_checked(10)?;
    let [b'T' | b't', time @ ..] = rest else {
        return None;
    };
    let days = date_days(date)?;
    let &[h0, h1, b':', m0, m1, b':', s0, s1, ref rest @ ..] = time else {
        return None;
    };
    let (hour, minute) = (number(&[h0, h1])?, number(&[m0, m1])?);
    let second = number(&[s0, s1])?;
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let (fraction, rest) = match rest {
        [b'.', after @ ..] => {
            let digits = after
                .iter()
                .take_while(|byte| byte.is_ascii_digit())
                .count();
            after.split_at_checked(digits).filter(|_| digits > 0)?
        }
        _ => (&[][..], rest),
    };
    let offset_seconds = offset_seconds(rest)?;
    Some(DateTime {
        days,
        hour,
        minute,
        second,
        fraction,
        offset_seconds,
    })
}

/// The offset `Z`, `z` or `±HH:MM`, in seconds east of UTC; `None` for anything else.
fn offset_seconds(offset: &[u8]) -> Option<i128> {
    match *offset {
        [b'Z' | b'z'] => Some(0),
        [sign @ (b'+' | b'-'), h0, h1, b':', m0, m1] => {
            let (hours, minutes) = (number(&[h0, h1])?, number(&[m0, m1])?);
            if hours > 23 || minutes > 59 {
                return None;
            }
            let seconds = hours * 3_600 + minutes * 60;
            Some(if sign == b'-' { -seconds } else { seconds })
        }
        _ => None,
    }
}

/// The instant of `text`, in nanoseconds since 1970-01-01T00:00:00Z: an RFC 3339 `date-time`
/// with any offset, without a leap second and with a fraction of at most nine digits; `None` for
/// any other text.
#[must_use]
pub fn parse_instant(text: &str) -> Option<i128> {
    parse_date_time(text)
        .filter(|date_time| {
            !date_time.is_leap_second() && date_time.fraction_digits() <= NANOSECOND_DIGITS
        })
        .map(|date_time| date_time.unix_nanoseconds())
}

/// Whether `text` has the form `YYYY-MM-DDTHH:MM:SS.ffffffZ`, ASCII digits in every other place,
/// whether or not its date exists. Two such texts compare as their instants do.
#[must_use]
pub fn has_utc_microseconds_form(text: &str) -> bool {
    text.len() == UTC_MICROSECONDS_LENGTH
        && text.bytes().enumerate().all(|(index, byte)| match index {
            4 | 7 => byte == b'-',
            10 => byte == b'T',
            13 | 16 => byte == b':',
            19 => byte == b'.',
            26 => byte == b'Z',
            _ => byte.is_ascii_digit(),
        })
}

/// The instant of `text`, in nanoseconds since 1970-01-01T00:00:00Z, when it has
/// [`has_utc_microseconds_form`], a date that exists and a time without a leap second; `None` for
/// any other text. Each instant to the microsecond has exactly one such text.
#[must_use]
pub fn parse_utc_microseconds(text: &str) -> Option<i128> {
    if !has_utc_microseconds_form(text) {
        return None;
    }
    parse_instant(text)
}
