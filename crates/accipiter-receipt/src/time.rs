//! The instants a receipt and its keys state: RFC 3339 in UTC with microseconds, the form of the
//! example of `contracts/receipt.md`.

mod instant;

use accipiter_ports::UtcTimestamp;

pub(crate) use instant::parse_rfc3339;

const NANOSECONDS_PER_MICROSECOND: i128 = 1_000;
const MICROSECONDS_PER_SECOND: i128 = 1_000_000;
const SECONDS_PER_DAY: i128 = 86_400;

/// The length of `YYYY-MM-DDTHH:MM:SS.ffffffZ`.
const FIXED_LENGTH: usize = 27;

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
/// past to the microsecond.
pub(crate) fn utc_microseconds(instant: UtcTimestamp) -> String {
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

/// Whether `text` has the form [`utc_microseconds`] writes, so that two such texts compare as
/// their instants do.
pub(crate) fn is_utc_microseconds(text: &str) -> bool {
    text.len() == FIXED_LENGTH
        && text.bytes().enumerate().all(|(index, byte)| match index {
            4 | 7 => byte == b'-',
            10 => byte == b'T',
            13 | 16 => byte == b':',
            19 => byte == b'.',
            26 => byte == b'Z',
            _ => byte.is_ascii_digit(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(unix_nanoseconds: i128) -> String {
        utc_microseconds(UtcTimestamp::from_unix_nanoseconds(unix_nanoseconds))
    }

    #[test]
    fn rcp_2_2_instants_are_utc_with_microseconds_truncated_toward_the_past() {
        assert_eq!(at(0), "1970-01-01T00:00:00.000000Z");
        assert_eq!(at(1_795_867_203_120_000_999), "2026-11-28T12:00:03.120000Z");
        assert_eq!(at(951_782_400_000_000_999), "2000-02-29T00:00:00.000000Z");
        assert_eq!(at(-1), "1969-12-31T23:59:59.999999Z");
        for nanoseconds in [0, 1_795_867_203_120_000_999, -1] {
            assert!(is_utc_microseconds(&at(nanoseconds)));
        }
    }

    #[test]
    fn rcp_4_3_only_the_fixed_form_is_accepted() {
        for text in [
            "2026-11-28T12:00:03Z",
            "2026-11-28T12:00:03.120000+00:00",
            "2026-11-28t12:00:03.120000Z",
            "2026-11-28T12:00:03.12000aZ",
        ] {
            assert!(!is_utc_microseconds(text), "{text}");
        }
    }
}
