//! The shared test vectors of the calendar: every crate that writes or reads a date relies on
//! them (ENG-4.1).

use super::*;

/// The last nanosecond of 9999-12-31, the last instant four digits of year hold.
const LAST_NANOSECOND: i128 = 253_402_300_799_999_999_999;

/// Days since 1970-01-01 and their civil dates: the epoch, the day before it, leap days of a
/// year divisible by 4, by 400 and not by 100, the first day of the calendar and its last day.
const DAYS: [(i128, (i128, i128, i128)); 9] = [
    (0, (1970, 1, 1)),
    (-1, (1969, 12, 31)),
    (11_016, (2000, 2, 29)),
    (11_017, (2000, 3, 1)),
    (19_782, (2024, 2, 29)),
    (47_541, (2100, 3, 1)),
    (20_454, (2026, 1, 1)),
    (-719_162, (1, 1, 1)),
    (2_932_896, (9999, 12, 31)),
];

#[test]
fn eng_4_1_days_and_civil_dates_convert_both_ways() {
    for (days, (year, month, day)) in DAYS {
        assert_eq!(civil_from_days(days), (year, month, day), "{days}");
        assert_eq!(days_from_civil(year, month, day), days, "{days}");
        assert!(is_valid_date(year, month, day), "{days}");
    }
    assert_eq!(days_from_civil(2026, 2, 31), days_from_civil(2026, 3, 3));
}

#[test]
fn eng_4_1_leap_years_follow_the_gregorian_rule() {
    for year in [2024, 2000, 1600, 0, 9996] {
        assert!(is_leap_year(year), "{year}");
        assert!(is_valid_date(year, 2, 29), "{year}");
    }
    for year in [2026, 1900, 2100, 9999] {
        assert!(!is_leap_year(year), "{year}");
        assert!(!is_valid_date(year, 2, 29), "{year}");
    }
    for (year, month, day) in [(2026, 0, 1), (2026, 13, 1), (2026, 4, 31), (2026, 1, 0)] {
        assert!(!is_valid_date(year, month, day), "{year}-{month}-{day}");
    }
}

#[test]
fn eng_4_1_instants_are_written_truncated_toward_the_past() {
    assert_eq!(date_text(0), "1970-01-01");
    assert_eq!(date_text(2_932_896), "9999-12-31");
    assert_eq!(day_of(-1), -1);
    assert_eq!(day_of(LAST_NANOSECOND), 2_932_896);
    let written = |nanoseconds, fraction| utc_date_time_text(nanoseconds, fraction);
    assert_eq!(written(0, FractionDigits::None), "1970-01-01T00:00:00Z");
    assert_eq!(
        written(-1, FractionDigits::Microseconds),
        "1969-12-31T23:59:59.999999Z"
    );
    assert_eq!(
        written(1_795_867_203_120_000_999, FractionDigits::Milliseconds),
        "2026-11-28T12:00:03.120Z"
    );
    assert_eq!(
        written(951_782_400_500_000_000, FractionDigits::Nanoseconds),
        "2000-02-29T00:00:00.500000000Z"
    );
    assert_eq!(
        written(LAST_NANOSECOND, FractionDigits::Microseconds),
        "9999-12-31T23:59:59.999999Z"
    );
    assert_eq!(
        date_time_text(5, FractionDigits::Nanoseconds),
        "1970-01-01T00:00:00.000000005"
    );
}

#[test]
fn eng_4_1_dates_are_read_only_when_they_exist() {
    for (days, (year, month, day)) in DAYS {
        assert_eq!(
            parse_date(&format!("{year:04}-{month:02}-{day:02}")),
            Some(days)
        );
    }
    for text in [
        "2023-02-29",
        "1900-02-29",
        "2026-11-31",
        "2024-13-01",
        "2024-00-10",
        "2024-1-01",
        "20240101",
        "+024-01-01",
        "２026-11-28",
    ] {
        assert_eq!(parse_date(text), None, "{text}");
    }
}

#[test]
fn eng_4_1_date_times_are_read_with_any_offset_and_fraction() {
    let noon = Some(1_795_867_200_000_000_000);
    for text in [
        "2026-11-28T12:00:00Z",
        "2026-11-28t12:00:00z",
        "2026-11-28T08:00:00-04:00",
        "2026-11-28T13:30:00+01:30",
        "2026-11-28T12:00:00.000000000Z",
    ] {
        assert_eq!(parse_instant(text), noon, "{text}");
    }
    assert_eq!(parse_instant("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(parse_instant("1969-12-31T23:59:59.999999999Z"), Some(-1));
    assert_eq!(
        parse_instant("9999-12-31T23:59:59.999999999Z"),
        Some(LAST_NANOSECOND)
    );
    assert_eq!(
        parse_instant("2026-11-28T12:00:00.25Z"),
        Some(1_795_867_200_250_000_000)
    );
    let leap = parse_date_time("2024-02-29T23:59:60+14:00").unwrap();
    assert!(leap.is_leap_second());
    assert_eq!(parse_instant("2024-02-29T23:59:60+14:00"), None);
    let long = parse_date_time("2026-11-28T12:00:00.1234567891Z").unwrap();
    assert_eq!(long.fraction_digits(), 10);
    assert_eq!(long.unix_nanoseconds(), 1_795_867_200_123_456_789);
    assert_eq!(parse_instant("2026-11-28T12:00:00.1234567891Z"), None);
}

#[test]
fn eng_4_1_what_rfc_3339_does_not_define_is_not_a_date_time() {
    for text in [
        "2026-11-28",
        "2026-11-28 12:00:00Z",
        "2026-11-28T12:00:00",
        "2026-11-28T12:00:00.Z",
        "2026-02-29T12:00:00Z",
        "2026-13-01T12:00:00Z",
        "2026-11-28T24:00:00Z",
        "2026-11-28T12:60:00Z",
        "2026-11-28T12:00:61Z",
        "2026-11-28T12:00:00+0400",
        "2026-11-28T12:00:00+24:00",
        "2026-11-28T12:00:00+04:60",
        "2026-11-28T12:00:00Zjunk",
        "２026-11-28T12:00:00Z",
    ] {
        assert_eq!(parse_date_time(text), None, "{text}");
    }
}

#[test]
fn eng_4_1_the_six_digit_utc_form_has_one_text_per_instant() {
    for nanoseconds in [
        0,
        -1_000,
        951_782_400_000_000_000,
        253_402_300_799_999_999_000,
    ] {
        let text = utc_date_time_text(nanoseconds, FractionDigits::Microseconds);
        assert!(has_utc_microseconds_form(&text), "{text}");
        assert_eq!(parse_utc_microseconds(&text), Some(nanoseconds), "{text}");
    }
    for text in [
        "2026-11-28T12:00:00Z",
        "2026-11-28T12:00:00.000000+00:00",
        "2026-11-28t12:00:00.000000Z",
        "2026-11-28T12:00:00.000000z",
        "2026-11-28T12:00:0a.000000Z",
        "+026-11-28T12:00:00.000000Z",
    ] {
        assert!(!has_utc_microseconds_form(text), "{text}");
        assert_eq!(parse_utc_microseconds(text), None, "{text}");
    }
    for text in [
        "2026-02-30T12:00:00.000000Z",
        "2026-11-28T24:00:00.000000Z",
        "2026-11-28T23:59:60.000000Z",
    ] {
        assert!(has_utc_microseconds_form(text), "{text}");
        assert_eq!(parse_utc_microseconds(text), None, "{text}");
    }
}
