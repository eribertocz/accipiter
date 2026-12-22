//! The instants a receipt and its keys state: RFC 3339 in UTC with microseconds, the form of the
//! example of `contracts/receipt.md`.

mod instant;

use accipiter_contracts::calendar::{
    FractionDigits, has_utc_microseconds_form, utc_date_time_text,
};
use accipiter_ports::UtcTimestamp;

pub(crate) use instant::parse_rfc3339;

/// `instant` as an RFC 3339 date-time in UTC with six digits of fraction, truncated toward the
/// past to the microsecond.
pub(crate) fn utc_microseconds(instant: UtcTimestamp) -> String {
    utc_date_time_text(instant.unix_nanoseconds(), FractionDigits::Microseconds)
}

/// Whether `text` has the form [`utc_microseconds`] writes, so that two such texts compare as
/// their instants do.
pub(crate) fn is_utc_microseconds(text: &str) -> bool {
    has_utc_microseconds_form(text)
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
