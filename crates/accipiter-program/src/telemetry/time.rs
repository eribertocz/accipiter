//! The time of an entry of the restricted technical log, as an RFC 3339 date-time in UTC.

use accipiter_contracts::calendar::{FractionDigits, utc_date_time_text};

/// `unix_nanoseconds` as an RFC 3339 date-time in UTC with nine digits of fraction, so that
/// every line has the same width and the lines sort by time.
pub fn rfc3339(unix_nanoseconds: i128) -> String {
    utc_date_time_text(unix_nanoseconds, FractionDigits::Nanoseconds)
}

#[cfg(test)]
mod tests {
    use accipiter_contracts::calendar::NANOSECONDS_PER_SECOND;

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
