//! The `date-time` format of JSON Schema: the `date-time` production of RFC 3339, section 5.6.
//!
//! ```text
//! date-time = full-date ("T" / "t") partial-time time-offset
//! full-date = 4DIGIT "-" 2DIGIT "-" 2DIGIT
//! partial-time = 2DIGIT ":" 2DIGIT ":" 2DIGIT ["." 1*DIGIT]
//! time-offset = "Z" / "z" / ("+" / "-") 2DIGIT ":" 2DIGIT
//! ```
//!
//! The ranges of RFC 3339 section 5.7 apply: the day exists in its month and year, hours are
//! 00 to 23, minutes 00 to 59 and seconds 00 to 60.

/// Whether `text` is an RFC 3339 date-time.
pub(crate) fn is_date_time(text: &str) -> bool {
    let bytes = text.as_bytes();
    match bytes.split_at_checked(10) {
        Some((date, [b'T' | b't', time @ ..])) if bytes.len() >= 20 => {
            is_full_date(date) && is_time_with_offset(time)
        }
        _ => false,
    }
}

fn is_full_date(date: &[u8]) -> bool {
    let &[y0, y1, y2, y3, b'-', m0, m1, b'-', d0, d1] = date else {
        return false;
    };
    let (Some(year), Some(month), Some(day)) = (
        number(&[y0, y1, y2, y3]),
        number(&[m0, m1]),
        number(&[d0, d1]),
    ) else {
        return false;
    };
    (1..=12).contains(&month) && (1..=days_in_month(year, month)).contains(&day)
}

fn is_time_with_offset(time: &[u8]) -> bool {
    let &[h0, h1, b':', m0, m1, b':', s0, s1, ref rest @ ..] = time else {
        return false;
    };
    let (Some(hour), Some(minute), Some(second)) =
        (number(&[h0, h1]), number(&[m0, m1]), number(&[s0, s1]))
    else {
        return false;
    };
    if hour > 23 || minute > 59 || second > 60 {
        return false;
    }
    let mut rest = rest;
    if let Some(fraction) = rest.strip_prefix(b".") {
        let digits = fraction
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        let Some((_, after)) = fraction.split_at_checked(digits).filter(|_| digits > 0) else {
            return false;
        };
        rest = after;
    }
    is_offset(rest)
}

fn is_offset(offset: &[u8]) -> bool {
    match *offset {
        [b'Z' | b'z'] => true,
        [b'+' | b'-', h0, h1, b':', m0, m1] => {
            matches!(
                (number(&[h0, h1]), number(&[m0, m1])),
                (Some(hours), Some(minutes)) if hours <= 23 && minutes <= 59
            )
        }
        _ => false,
    }
}

/// The value of a run of ASCII digits, or `None` if any byte is not a digit.
fn number(digits: &[u8]) -> Option<u32> {
    digits.iter().try_fold(0_u32, |total, byte| {
        byte.is_ascii_digit()
            .then(|| total * 10 + u32::from(byte - b'0'))
    })
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        2 if year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400)) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

#[cfg(test)]
mod tests {
    use super::is_date_time;

    #[test]
    fn accepts_the_forms_of_rfc_3339() {
        for text in [
            "2026-11-28T12:00:03.120000Z",
            "2026-11-28T08:00:00.000000-04:00",
            "2026-11-28t06:00:00z",
            "2024-02-29T23:59:60+14:00",
        ] {
            assert!(is_date_time(text), "{text}");
        }
    }

    #[test]
    fn rejects_what_rfc_3339_does_not_define() {
        for text in [
            "2026-11-28",
            "2026-11-28 12:00:00Z",
            "2026-11-28T12:00:00",
            "2026-11-28T12:00:00.Z",
            "2026-02-29T12:00:00Z",
            "2026-13-01T12:00:00Z",
            "2026-11-28T24:00:00Z",
            "2026-11-28T12:00:00+0400",
            "2026-11-28T12:00:00+24:00",
            "2026-11-28T12:00:00Zjunk",
            "２026-11-28T12:00:00Z",
        ] {
            assert!(!is_date_time(text), "{text}");
        }
    }
}
