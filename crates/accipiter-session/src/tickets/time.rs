//! The instants a session stores: RFC 3339 in UTC with exactly six fractional digits and `Z`
//! (`2026-11-28T12:00:00.000000Z`), the form of `signs_from` (SES-2.9) and of `expires_at`
//! (SES-7.2). [`UtcTimestamp::rfc3339_microseconds`] writes it; [`parse`] reads it back.

use accipiter_ports::UtcTimestamp;

/// The length of `YYYY-MM-DDTHH:MM:SS.ffffffZ`.
const LENGTH: usize = 27;

const NANOSECONDS_PER_SECOND: i128 = 1_000_000_000;
const NANOSECONDS_PER_MICROSECOND: i128 = 1_000;
const SECONDS_PER_DAY: i128 = 86_400;

/// The instant of the `NumericDate` `seconds` (RFC 7519).
pub(crate) fn from_seconds(seconds: i64) -> UtcTimestamp {
    UtcTimestamp::from_unix_nanoseconds(i128::from(seconds) * NANOSECONDS_PER_SECOND)
}

/// The days from 1970-01-01 to the civil date `year-month-day`.
fn days_from_civil(year: i128, month: i128, day: i128) -> i128 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month_index = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The number written by the ASCII digits `digits`.
fn number(digits: &[u8]) -> Option<i128> {
    digits.iter().try_fold(0_i128, |total, byte| {
        byte.is_ascii_digit()
            .then(|| total * 10 + i128::from(byte - b'0'))
    })
}

/// The instant written as `YYYY-MM-DDTHH:MM:SS.ffffffZ`, or `None` for any other text. A text
/// is accepted only when writing its instant gives it back, so each instant has one text.
pub(crate) fn parse(text: &str) -> Option<UtcTimestamp> {
    let bytes = text.as_bytes();
    let separators = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
    let shaped = bytes.len() == LENGTH
        && separators
            .iter()
            .all(|(index, byte)| bytes.get(*index) == Some(byte))
        && bytes.get(19) == Some(&b'.')
        && bytes.get(26) == Some(&b'Z');
    if !shaped {
        return None;
    }
    let field = |from: usize, to: usize| bytes.get(from..to).and_then(number);
    let days = days_from_civil(field(0, 4)?, field(5, 7)?, field(8, 10)?);
    let seconds =
        days * SECONDS_PER_DAY + field(11, 13)? * 3600 + field(14, 16)? * 60 + field(17, 19)?;
    let nanoseconds =
        seconds * NANOSECONDS_PER_SECOND + field(20, 26)? * NANOSECONDS_PER_MICROSECOND;
    let instant = UtcTimestamp::from_unix_nanoseconds(nanoseconds);
    (instant.rfc3339_microseconds() == text).then_some(instant)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ses_7_2_the_six_digit_form_reads_back_to_its_instant() {
        for nanoseconds in [0, 1_795_867_203_120_000_000, 951_782_400_000_000_000] {
            let instant = UtcTimestamp::from_unix_nanoseconds(nanoseconds);
            assert_eq!(parse(&instant.rfc3339_microseconds()), Some(instant));
        }
        assert_eq!(
            parse("2026-11-28T12:00:00.000000Z"),
            Some(from_seconds(1_795_867_200))
        );
    }

    #[test]
    fn ses_7_2_every_other_form_is_refused() {
        for text in [
            "2026-11-28T12:00:00Z",
            "2026-11-28T12:00:00.000000+00:00",
            "2026-11-28t12:00:00.000000Z",
            "2026-02-30T12:00:00.000000Z",
            "2026-11-28T24:00:00.000000Z",
            "2026-11-28T12:00:0a.000000Z",
            "+026-11-28T12:00:00.000000Z",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
