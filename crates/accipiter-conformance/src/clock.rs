//! The instants of a case (CFS-3.11).

use accipiter_contracts::Timestamp;
use accipiter_contracts::calendar::parse_date;

/// The nanoseconds of one second.
pub const SECOND: i128 = 1_000_000_000;

/// The instant that `text`, an RFC 3339 date-time in UTC, names, in nanoseconds since the Unix
/// epoch; `None` for any other text.
#[must_use]
pub fn instant(text: &str) -> Option<i128> {
    Timestamp::try_from(text.to_owned()).ok()?;
    let (date, time) = text.strip_suffix(['Z', 'z'])?.split_once(['T', 't'])?;
    let (time, fraction) = time.split_once('.').unwrap_or((time, ""));
    let mut parts = time.split(':').map(str::parse::<i128>);
    let (hours, minutes, seconds) = (parts.next()?, parts.next()?, parts.next()?);
    let in_day = hours.ok()? * 3600 + minutes.ok()? * 60 + seconds.ok()?;
    let nanoseconds = format!("{fraction:0<9}").get(..9)?.parse::<i128>().ok()?;
    Some((parse_date(date)? * 86_400 + in_day) * SECOND + nanoseconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cfs_3_11_an_instant_in_utc_is_read_to_the_nanosecond() {
        assert_eq!(instant("1970-01-01T00:00:00Z"), Some(0));
        let expected = Some(1_795_867_203_120_000_000);
        assert_eq!(instant("2026-11-28T12:00:03.12Z"), expected);
        assert_eq!(instant("2026-03-01T12:00:00+01:00"), None);
        assert_eq!(instant("2026-03-01"), None);
    }
}
