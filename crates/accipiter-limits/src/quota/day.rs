//! The days of the business time zone: from midnight to midnight, whatever their length
//! (LIM-4.4a).

use accipiter_ports::{UtcDay, UtcTimestamp};
use jiff::civil::{Date, Time};
use jiff::tz::{Offset, TimeZone, TimeZoneDatabase};
use jiff::{Error, Timestamp};

use super::TechnicalLog;

const NANOSECONDS_PER_SECOND: i128 = 1_000_000_000;

/// The calendar of a time zone, from the time zones this program carries and never those of the
/// system, so that every replica has the same days.
pub struct BusinessDays(TimeZone);

impl BusinessDays {
    /// The days of `time_zone`, an IANA name. A name that the program does not know has the days
    /// of UTC, and `log` is told so.
    pub fn of(time_zone: &str, log: &TechnicalLog) -> Self {
        let zone = TimeZoneDatabase::bundled().get(time_zone);
        Self(zone.unwrap_or_else(|_| {
            log("the daily quota counts the days of UTC: unknown time zone");
            TimeZone::UTC
        }))
    }

    /// The calendar day of `now`: its date there, not a period of UTC.
    pub fn day_of(&self, now: UtcTimestamp) -> UtcDay {
        self.date_of(now)
            .and_then(day_named)
            .unwrap_or_else(|_| UtcDay::of(now))
    }

    /// The seconds from `now` to the next midnight, rounded up and never below 1.
    pub fn seconds_left(&self, now: UtcTimestamp) -> u64 {
        let midnight = self.next_midnight(now).unwrap_or_else(|_| {
            let tomorrow = UtcDay::of(now).plus(1);
            tomorrow.start().unix_nanoseconds()
        });
        let left = midnight.saturating_sub(now.unix_nanoseconds()).max(1);
        let seconds = left.saturating_add(NANOSECONDS_PER_SECOND - 1) / NANOSECONDS_PER_SECOND;
        u64::try_from(seconds).unwrap_or(u64::MAX)
    }

    fn date_of(&self, now: UtcTimestamp) -> Result<Date, Error> {
        let now = Timestamp::from_nanosecond(now.unix_nanoseconds())?;
        Ok(self.0.to_datetime(now).date())
    }

    /// The first instant of the day after that of `now`. Where a clock change skips midnight, the
    /// day starts when the change ends.
    fn next_midnight(&self, now: UtcTimestamp) -> Result<i128, Error> {
        let midnight = self.date_of(now)?.tomorrow()?.to_datetime(Time::midnight());
        let start = self.0.to_ambiguous_timestamp(midnight).compatible()?;
        Ok(start.as_nanosecond())
    }
}

/// The day that has the name of `date`.
fn day_named(date: Date) -> Result<UtcDay, Error> {
    let start = Offset::UTC.to_timestamp(date.to_datetime(Time::midnight()))?;
    Ok(UtcDay::of(UtcTimestamp::from_unix_nanoseconds(
        start.as_nanosecond(),
    )))
}

#[cfg(test)]
mod tests {
    use accipiter_ports::parse_instant;

    use super::*;

    fn at(zone: &str, instant: &str) -> (String, u64) {
        let log: TechnicalLog = std::sync::Arc::new(|_: &str| {});
        let days = BusinessDays::of(zone, &log);
        let now = parse_instant(instant).unwrap();
        (days.day_of(now).text(), days.seconds_left(now))
    }

    fn day(name: &str, seconds: u64) -> (String, u64) {
        (name.to_owned(), seconds)
    }

    #[test]
    fn lim_4_4a_the_day_is_that_of_the_business_time_zone() {
        let instant = "2026-12-25T03:59:59.5Z";
        assert_eq!(at("America/La_Paz", instant), day("2026-12-24", 1));
        assert_eq!(at("UTC", instant), day("2026-12-25", 72_001));
        let midnight = "2026-12-25T04:00:00Z";
        assert_eq!(at("America/La_Paz", midnight), day("2026-12-25", 86_400));
    }

    #[test]
    fn lim_4_4a_a_day_has_the_length_that_its_clock_change_gives_it() {
        // Madrid: 23 hours on 2026-03-29, 25 hours on 2026-10-25.
        let short = at("Europe/Madrid", "2026-03-28T23:00:00Z");
        assert_eq!(short, day("2026-03-29", 23 * 3_600));
        let long = at("Europe/Madrid", "2026-10-24T22:00:00Z");
        assert_eq!(long, day("2026-10-25", 25 * 3_600));
    }

    #[test]
    fn lim_4_4a_a_day_whose_midnight_is_skipped_starts_when_the_change_ends() {
        // Santiago goes from 23:59:59 to 01:00 on 2026-09-06.
        let before = at("America/Santiago", "2026-09-06T03:00:00Z");
        assert_eq!(before, day("2026-09-05", 3_600));
        let after = at("America/Santiago", "2026-09-06T04:00:00Z");
        assert_eq!(after, day("2026-09-06", 23 * 3_600));
    }

    #[test]
    fn lim_4_4a_an_instant_past_the_calendar_has_its_day_of_utc() {
        let last = at("America/La_Paz", "9999-12-31T12:00:00Z");
        assert_eq!(last, day("9999-12-31", 12 * 3_600));
    }

    #[test]
    fn lim_4_4a_an_unknown_time_zone_has_the_days_of_utc() {
        let instant = "2026-12-25T23:00:00Z";
        assert_eq!(at("Nowhere/Land", instant), day("2026-12-25", 3_600));
    }
}
