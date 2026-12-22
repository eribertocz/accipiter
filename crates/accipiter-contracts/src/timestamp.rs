//! The `date-time` format of JSON Schema: the `date-time` production of RFC 3339, section 5.6.
//!
//! ```text
//! date-time = full-date ("T" / "t") partial-time time-offset
//! full-date = 4DIGIT "-" 2DIGIT "-" 2DIGIT
//! partial-time = 2DIGIT ":" 2DIGIT ":" 2DIGIT ["." 1*DIGIT]
//! time-offset = "Z" / "z" / ("+" / "-") 2DIGIT ":" 2DIGIT
//! ```
//!
//! The ranges of RFC 3339 section 5.7 apply: the day exists in its month and year, hours are
//! 00 to 23, minutes 00 to 59 and seconds 00 to 60.

/// Whether `text` is an RFC 3339 date-time.
pub(crate) fn is_date_time(text: &str) -> bool {
    crate::calendar::parse_date_time(text).is_some()
}

#[cfg(test)]
mod tests {
    use super::is_date_time;

    #[test]
    fn accepts_the_forms_of_rfc_3339() {
        for text in [
            "2026-11-28T12:00:03.120000Z",
            "2026-11-28T08:00:00.000000-04:00",
            "2026-11-28t06:00:00z",
            "2024-02-29T23:59:60+14:00",
        ] {
            assert!(is_date_time(text), "{text}");
        }
    }

    #[test]
    fn rejects_what_rfc_3339_does_not_define() {
        for text in [
            "2026-11-28",
            "2026-11-28 12:00:00Z",
            "2026-11-28T12:00:00",
            "2026-11-28T12:00:00.Z",
            "2026-02-29T12:00:00Z",
            "2026-13-01T12:00:00Z",
            "2026-11-28T24:00:00Z",
            "2026-11-28T12:00:00+0400",
            "2026-11-28T12:00:00+24:00",
            "2026-11-28T12:00:00Zjunk",
            "２026-11-28T12:00:00Z",
        ] {
            assert!(!is_date_time(text), "{text}");
        }
    }
}
