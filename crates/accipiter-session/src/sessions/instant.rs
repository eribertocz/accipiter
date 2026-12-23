//! The instants a session reads and writes: an RFC 3339 instant with any offset read as an
//! instant (SES-4.1), the expiry as RFC 3339 in UTC with whole seconds (`contracts/session.md`)
//! and the instant of issue truncated to whole seconds (SES-3.6).

use accipiter_contracts::Timestamp;
use accipiter_contracts::calendar::{NANOSECONDS_PER_SECOND, parse_date_time};
use accipiter_ports::UtcTimestamp;

/// The instant of `timestamp`, already checked as an RFC 3339 date-time with its offset. A
/// fraction finer than the nanosecond is truncated, and a leap second counts as the first second
/// of the next minute.
pub(crate) fn instant(timestamp: &Timestamp) -> Option<UtcTimestamp> {
    parse_date_time(timestamp.as_str())
        .map(|date_time| UtcTimestamp::from_unix_nanoseconds(date_time.unix_nanoseconds()))
}

/// `instant` truncated toward the past to whole seconds since the Unix epoch.
pub(crate) fn whole_seconds(instant: UtcTimestamp) -> i64 {
    let seconds = instant
        .unix_nanoseconds()
        .div_euclid(NANOSECONDS_PER_SECOND);
    i64::try_from(seconds).unwrap_or(if seconds < 0 { i64::MIN } else { i64::MAX })
}

/// The instant of the `NumericDate` `seconds`.
pub(crate) fn from_seconds(seconds: i64) -> UtcTimestamp {
    UtcTimestamp::from_unix_nanoseconds(i128::from(seconds) * NANOSECONDS_PER_SECOND)
}

/// The `NumericDate` `seconds` written as RFC 3339 in UTC with whole seconds, such as
/// `2026-11-28T12:00:00Z`.
pub(crate) fn whole_seconds_text(seconds: i64) -> Option<Timestamp> {
    let written = from_seconds(seconds).rfc3339_microseconds();
    let whole = written.strip_suffix(".000000Z")?;
    Timestamp::try_from(format!("{whole}Z")).ok()
}

/// `instant` written in UTC with exactly six fractional digits and `Z`, the form of a default
/// `reference_time` (SES-3.5).
pub(crate) fn default_reference(instant: UtcTimestamp) -> Option<Timestamp> {
    Timestamp::try_from(instant.rfc3339_microseconds()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Option<UtcTimestamp> {
        instant(&Timestamp::try_from(text.to_owned()).unwrap())
    }

    #[test]
    fn ses_4_1_an_instant_with_an_offset_is_read_in_utc() {
        let noon = Some(from_seconds(1_795_867_200));
        assert_eq!(read("2026-11-28T12:00:00Z"), noon);
        assert_eq!(read("2026-11-28T08:00:00-04:00"), noon);
        assert_eq!(read("2026-11-28T13:30:00+01:30"), noon);
        assert_eq!(
            read("2026-11-28T12:00:00.1234567891Z"),
            Some(UtcTimestamp::from_unix_nanoseconds(
                1_795_867_200_123_456_789
            ))
        );
        assert_eq!(
            read("2026-11-28T12:00:00.5z"),
            Some(UtcTimestamp::from_unix_nanoseconds(
                1_795_867_200_500_000_000
            ))
        );
    }

    #[test]
    fn ses_3_6_the_issue_is_truncated_to_whole_seconds() {
        let instant = UtcTimestamp::from_unix_nanoseconds(1_795_867_200_999_999_999);
        assert_eq!(whole_seconds(instant), 1_795_867_200);
        let before_epoch = UtcTimestamp::from_unix_nanoseconds(-1);
        assert_eq!(whole_seconds(before_epoch), -1);
    }

    #[test]
    fn ses_3_8_the_expiry_is_written_in_utc_with_whole_seconds() {
        assert_eq!(
            whole_seconds_text(1_795_896_000).unwrap().as_str(),
            "2026-11-28T20:00:00Z"
        );
        assert_eq!(
            default_reference(from_seconds(1_795_867_200))
                .unwrap()
                .as_str(),
            "2026-11-28T12:00:00.000000Z"
        );
    }
}
