//! The instants and days a reader of the audit log gives: an RFC 3339 date-time, and a UTC day
//! `YYYY-MM-DD` (AUD-8.1a, AUD-8.5a).

use accipiter_contracts::calendar::{
    self, NANOSECONDS_PER_SECOND, SECONDS_PER_DAY, date_text, day_of, parse_date,
};

use crate::UtcTimestamp;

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
        Self(i64::try_from(day_of(instant.unix_nanoseconds())).unwrap_or(i64::MAX))
    }

    /// The day written `YYYY-MM-DD`; `None` for any other text or an impossible date.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        parse_date(text).map(|days| Self(i64::try_from(days).unwrap_or(i64::MAX)))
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
        date_text(i128::from(self.0))
    }
}

/// The instant of `text`, an RFC 3339 `date-time` (`YYYY-MM-DDTHH:MM:SS`, an optional fraction
/// of up to nine digits, then `Z` or `±HH:MM`); `None` for any other text or an impossible date.
#[must_use]
pub fn parse_instant(text: &str) -> Option<UtcTimestamp> {
    calendar::parse_instant(text).map(UtcTimestamp::from_unix_nanoseconds)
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
