//! The date of a signed request: `x-amz-date` and the day of the scope.

use accipiter_contracts::calendar::{NANOSECONDS_PER_SECOND, SECONDS_PER_DAY, civil_from_days};
use accipiter_ports::UtcTimestamp;

/// The last second of year 9999, the last one the format holds.
const LAST_SECOND: i128 = 253_402_300_799;

/// A UTC instant, to the second, as Signature Version 4 writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AmzDate {
    timestamp: String,
}

impl AmzDate {
    /// The date of `instant`, truncated to the second, or `None` before 1970 or after 9999.
    #[must_use]
    pub fn from_timestamp(instant: UtcTimestamp) -> Option<Self> {
        let seconds = instant
            .unix_nanoseconds()
            .div_euclid(NANOSECONDS_PER_SECOND);
        if !(0..=LAST_SECOND).contains(&seconds) {
            return None;
        }
        let days = seconds / SECONDS_PER_DAY;
        let of_day = seconds % SECONDS_PER_DAY;
        let (year, month, day) = civil_from_days(days);
        Some(Self {
            timestamp: format!(
                "{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z",
                of_day / 3_600,
                of_day % 3_600 / 60,
                of_day % 60
            ),
        })
    }

    /// `YYYYMMDDTHHMMSSZ`: the value of `x-amz-date`.
    #[must_use]
    pub fn timestamp(&self) -> &str {
        &self.timestamp
    }

    /// `YYYYMMDD`: the day of the credential scope.
    #[must_use]
    pub fn day(&self) -> &str {
        self.timestamp.get(..8).unwrap_or_default()
    }
}
