//! Reading the texts of Menura CON-4 exactly: decimals, dates, times, timestamps and UUIDs.
//! Nothing here goes through a binary float or reads a session setting (Menura EXE-2.1).

/// Microseconds in one day.
const DAY_MICROSECONDS: i64 = 86_400_000_000;

/// The unscaled integer of the decimal `text` of scale `scale` and at most `precision` digits:
/// an optional `-`, digits, and, when `scale` is not zero, `.` and exactly `scale` digits.
#[must_use]
pub fn decimal(text: &str, precision: u8, scale: u8) -> Option<i128> {
    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (whole, fraction) = match digits.split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (digits, ""),
    };
    let all_digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    if whole.is_empty() || fraction.len() != usize::from(scale) || scale > precision {
        return None;
    }
    if !all_digits(whole) || !all_digits(fraction) || (scale > 0 && !digits.contains('.')) {
        return None;
    }
    let significant = whole.trim_start_matches('0').len() + fraction.len();
    if significant > usize::from(precision) {
        return None;
    }
    let magnitude: i128 = format!("{whole}{fraction}").parse().ok()?;
    Some(if negative { -magnitude } else { magnitude })
}

/// The days since 1970-01-01 of the date `YYYY-MM-DD` of the proleptic Gregorian calendar.
#[must_use]
pub fn date(text: &str) -> Option<i32> {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let year = number(text.get(0..4)?)?;
    let month = number(text.get(5..7)?)?;
    let day = number(text.get(8..10)?)?;
    if !(1..=12).contains(&month) || day < 1 || day > month_days(year, month) {
        return None;
    }
    i32::try_from(days_from_civil(year, month, day)).ok()
}

/// The microseconds since midnight of the time `HH:MM:SS[.f]`. A fraction of more than six
/// significant digits cannot be bound exactly and gives `None` (Menura EXE-2.5).
#[must_use]
pub fn time(text: &str) -> Option<i64> {
    let (clock, fraction) = match text.split_once('.') {
        Some((clock, fraction)) => (clock, Some(fraction)),
        None => (text, None),
    };
    let bytes = clock.as_bytes();
    if bytes.len() != 8 || bytes.get(2) != Some(&b':') || bytes.get(5) != Some(&b':') {
        return None;
    }
    let hours = number(clock.get(0..2)?)?;
    let minutes = number(clock.get(3..5)?)?;
    let seconds = number(clock.get(6..8)?)?;
    if hours > 23 || minutes > 59 || seconds > 59 {
        return None;
    }
    let micros = match fraction {
        None => 0,
        Some(fraction) => fraction_micros(fraction)?,
    };
    Some(((hours * 60 + minutes) * 60 + seconds) * 1_000_000 + micros)
}

/// The microseconds since 1970-01-01T00:00:00 of the wall-clock timestamp
/// `YYYY-MM-DDTHH:MM:SS[.f]`.
#[must_use]
pub fn timestamp(text: &str) -> Option<i64> {
    let (day, clock) = text.split_once('T')?;
    let days = i64::from(date(day)?);
    days.checked_mul(DAY_MICROSECONDS)?
        .checked_add(time(clock)?)
}

/// The text `YYYY-MM-DDTHH:MM:SS[.f]Z` of an instant in UTC, with `Z` replaced by `+00:00`, as
/// `TIMESTAMP WITH TIME ZONE` reads it exactly whatever the session time zone (Menura EXE-2.3).
#[must_use]
pub fn instant_text(text: &str) -> Option<String> {
    let wall = text.strip_suffix('Z')?;
    timestamp(wall)?;
    Some(format!("{wall}+00:00"))
}

/// Whether `text` is a UUID in its canonical form: lowercase hexadecimal, hyphenated 8-4-4-4-12.
#[must_use]
pub fn is_uuid(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    groups.iter().map(|group| group.len()).eq([8, 4, 4, 4, 12])
        && groups.iter().all(|group| {
            group
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        })
}

/// The microseconds of a fraction of 1 to 9 digits, or `None` when it has a significant digit
/// beyond the sixth.
fn fraction_micros(fraction: &str) -> Option<i64> {
    if fraction.is_empty() || fraction.len() > 9 || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (kept, rest) = fraction.split_at(fraction.len().min(6));
    if rest.bytes().any(|byte| byte != b'0') {
        return None;
    }
    let value: i64 = kept.parse().ok()?;
    let padding = u32::try_from(6 - kept.len()).ok()?;
    Some(value * 10_i64.pow(padding))
}

fn number(text: &str) -> Option<i64> {
    if text.bytes().all(|byte| byte.is_ascii_digit()) {
        text.parse().ok()
    } else {
        None
    }
}

const fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

const fn month_days(year: i64, month: i64) -> i64 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The days since 1970-01-01 of a date of the proleptic Gregorian calendar.
const fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let shifted_month = (month + 9) % 12;
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exd_5_2_a_decimal_is_its_unscaled_integer() {
        assert_eq!(decimal("-12.50", 4, 2), Some(-1250));
        assert_eq!(decimal("0.00", 3, 2), Some(0));
        assert_eq!(decimal("45", 2, 0), Some(45));
        assert_eq!(
            decimal("12345678901234567890123456789012345.678", 38, 3),
            Some(12_345_678_901_234_567_890_123_456_789_012_345_678)
        );
    }

    #[test]
    fn exd_5_3_a_decimal_outside_its_form_is_refused() {
        for text in [
            "12.5", "12.500", "1.2e3", "", "-", ".50", "123.45", "1,00", "+1.00",
        ] {
            assert_eq!(decimal(text, 4, 2), None, "{text}");
        }
    }

    #[test]
    fn exd_5_2_dates_are_days_of_the_proleptic_gregorian_calendar() {
        assert_eq!(date("1970-01-01"), Some(0));
        assert_eq!(date("2000-03-01"), Some(11_017));
        assert_eq!(date("1969-12-31"), Some(-1));
        assert_eq!(date("0001-01-01"), Some(-719_162));
        assert_eq!(date("2024-02-29"), Some(19_782));
        for text in [
            "2023-02-29",
            "2024-13-01",
            "2024-1-01",
            "20240101",
            "2024-00-10",
        ] {
            assert_eq!(date(text), None, "{text}");
        }
    }

    #[test]
    fn exd_5_2_times_and_timestamps_are_exact_microseconds() {
        assert_eq!(time("00:00:01.5"), Some(1_500_000));
        assert_eq!(time("23:59:59.123456"), Some(86_399_123_456));
        assert_eq!(time("01:00:00.123456000"), Some(3_600_123_456));
        assert_eq!(time("01:00:00.1234567"), None);
        assert_eq!(time("24:00:00"), None);
        assert_eq!(timestamp("1970-01-02T00:00:00"), Some(DAY_MICROSECONDS));
        assert_eq!(
            instant_text("2026-03-01T10:00:00.25Z").as_deref(),
            Some("2026-03-01T10:00:00.25+00:00")
        );
        assert_eq!(instant_text("2026-03-01T10:00:00"), None);
    }

    #[test]
    fn exd_5_2_a_uuid_is_lowercase_and_hyphenated() {
        assert!(is_uuid("a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11"));
        assert!(!is_uuid("A0EEBC99-9C0B-4EF8-BB6D-6BB9BD380A11"));
        assert!(!is_uuid("a0eebc999c0b4ef8bb6d6bb9bd380a11"));
    }
}
