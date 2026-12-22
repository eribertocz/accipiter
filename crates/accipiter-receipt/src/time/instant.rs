//! Reading an RFC 3339 date-time with any offset as an instant: the `data_as_of` of a manifest,
//! whose age the receipt compares with its `fresh` (RCP-2.5, RCP-2.5a).

use accipiter_ports::UtcTimestamp;

/// The instant of `text`, an RFC 3339 `date-time` (`YYYY-MM-DDTHH:MM:SS`, an optional fraction
/// of up to nine digits, then `Z` or `±HH:MM`); `None` for any other text or an impossible date.
pub(crate) fn parse_rfc3339(text: &str) -> Option<UtcTimestamp> {
    accipiter_ports::parse_instant(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nanoseconds(text: &str) -> Option<i128> {
        parse_rfc3339(text).map(UtcTimestamp::unix_nanoseconds)
    }

    #[test]
    fn rcp_2_5a_a_date_time_with_any_offset_is_its_instant() {
        let expected = Some(1_795_844_400_000_000_000);
        assert_eq!(nanoseconds("2026-11-28T05:40:00Z"), expected);
        assert_eq!(nanoseconds("2026-11-28T01:40:00-04:00"), expected);
        assert_eq!(nanoseconds("2026-11-28T06:40:00+01:00"), expected);
        assert_eq!(nanoseconds("2026-11-28t05:40:00z"), expected);
        assert_eq!(
            nanoseconds("2026-11-28T05:40:00.25Z"),
            Some(1_795_844_400_250_000_000)
        );
        assert_eq!(nanoseconds("1969-12-31T23:59:59.999999999Z"), Some(-1));
    }

    #[test]
    fn rcp_2_5a_any_other_text_is_not_an_instant() {
        for text in [
            "2026-11-28",
            "2026-11-28 05:40:00Z",
            "2026-11-28T05:40:00",
            "2026-02-30T05:40:00Z",
            "2026-11-28T24:00:00Z",
            "2026-11-28T05:40:00.Z",
            "2026-11-28T05:40:00.1234567890Z",
            "2026-11-28T05:40:00+0400",
            "2026-11-28T05:40:00+24:00",
            "2026-11-28T05:40:00Zx",
        ] {
            assert_eq!(parse_rfc3339(text), None, "{text}");
        }
    }
}
