//! Reading an RFC 3339 date-time with any offset as an instant: the `data_as_of` of a manifest,
//! whose age the receipt compares with its `fresh` (RCP-2.5, RCP-2.5a).

use accipiter_ports::UtcTimestamp;

const NANOSECONDS_PER_SECOND: i128 = 1_000_000_000;
const SECONDS_PER_DAY: i128 = 86_400;

/// The instant of `text`, an RFC 3339 `date-time` (`YYYY-MM-DDTHH:MM:SS`, an optional fraction
/// of up to nine digits, then `Z` or `±HH:MM`); `None` for any other text or an impossible date.
pub(crate) fn parse_rfc3339(text: &str) -> Option<UtcTimestamp> {
    let bytes = text.as_bytes();
    let fixed = [(4, b'-'), (7, b'-'), (13, b':'), (16, b':')];
    let shaped = bytes.len() >= 20
        && fixed.iter().all(|(at, byte)| bytes.get(*at) == Some(byte))
        && matches!(bytes.get(10), Some(b'T' | b't'));
    if !shaped {
        return None;
    }
    let field = |from: usize, to: usize| bytes.get(from..to).and_then(number);
    let (year, month, day) = (field(0, 4)?, field(5, 7)?, field(8, 10)?);
    let (hour, minute, second) = (field(11, 13)?, field(14, 16)?, field(17, 19)?);
    let valid = (1..=12).contains(&month)
        && (1..=days_in_month(year, month)).contains(&day)
        && hour < 24
        && minute < 60
        && second < 60;
    if !valid {
        return None;
    }
    let (fraction, rest) = fraction(bytes.get(19..)?)?;
    let offset = offset_seconds(rest)?;
    let seconds =
        days_from_civil(year, month, day) * SECONDS_PER_DAY + hour * 3_600 + minute * 60 + second
            - offset;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn nanoseconds(text: &str) -> Option<i128> {
        parse_rfc3339(text).map(UtcTimestamp::unix_nanoseconds)
    }

    #[test]
    fn rcp_2_5a_a_date_time_with_any_offset_is_its_instant() {
        let expected = Some(1_795_844_400_000_000_000);
        assert_eq!(nanoseconds("2026-11-28T05:40:00Z"), expected);
        assert_eq!(nanoseconds("2026-11-28T01:40:00-04:00"), expected);
        assert_eq!(nanoseconds("2026-11-28T06:40:00+01:00"), expected);
        assert_eq!(nanoseconds("2026-11-28t05:40:00z"), expected);
        assert_eq!(
            nanoseconds("2026-11-28T05:40:00.25Z"),
            Some(1_795_844_400_250_000_000)
        );
        assert_eq!(nanoseconds("1969-12-31T23:59:59.999999999Z"), Some(-1));
    }

    #[test]
    fn rcp_2_5a_any_other_text_is_not_an_instant() {
        for text in [
            "2026-11-28",
            "2026-11-28 05:40:00Z",
            "2026-11-28T05:40:00",
            "2026-02-30T05:40:00Z",
            "2026-11-28T24:00:00Z",
            "2026-11-28T05:40:00.Z",
            "2026-11-28T05:40:00.1234567890Z",
            "2026-11-28T05:40:00+0400",
            "2026-11-28T05:40:00+24:00",
            "2026-11-28T05:40:00Zx",
        ] {
            assert_eq!(parse_rfc3339(text), None, "{text}");
        }
    }
}
