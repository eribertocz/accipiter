//! The instants of the injected clock in the forms of the telemetry: an RFC 3339 date-time in UTC
//! for the restricted technical log, and the time of the OpenTelemetry crates.

use std::time::SystemTime;

use accipiter_contracts::calendar::{FractionDigits, NANOSECONDS_PER_SECOND, utc_date_time_text};
use accipiter_core::UtcTimestamp;

/// `unix_nanoseconds` as an RFC 3339 date-time in UTC with nine digits of fraction, so that
/// every line has the same width and the lines sort by time.
pub fn rfc3339(unix_nanoseconds: i128) -> String {
    utc_date_time_text(unix_nanoseconds, FractionDigits::Nanoseconds)
}

/// `instant` as the time of the OpenTelemetry crates. The value is built from its seconds and
/// nanoseconds since the Unix epoch by the `serde` form of [`SystemTime`], so that no clock is
/// read or named here (ENG-4.2). `None` for an instant before 1970, which no clock of Accipiter
/// gives.
pub fn system_time(instant: UtcTimestamp) -> Option<SystemTime> {
    let nanoseconds = instant.unix_nanoseconds();
    let seconds = u64::try_from(nanoseconds.div_euclid(NANOSECONDS_PER_SECOND)).ok()?;
    let fraction = u32::try_from(nanoseconds.rem_euclid(NANOSECONDS_PER_SECOND)).ok()?;
    serde_json::from_value(serde_json::json!({
        "secs_since_epoch": seconds,
        "nanos_since_epoch": fraction,
    }))
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ops_5_3_the_time_is_rfc_3339_in_utc_with_nine_digits() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00.000000000Z");
        assert_eq!(
            rfc3339(951_782_400 * NANOSECONDS_PER_SECOND + 500_000_000),
            "2000-02-29T00:00:00.500000000Z"
        );
        assert_eq!(rfc3339(-1), "1969-12-31T23:59:59.999999999Z");
    }
}
