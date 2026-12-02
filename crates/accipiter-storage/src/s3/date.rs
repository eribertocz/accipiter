//! The date of a signed request: `x-amz-date` and the day of the scope.

use accipiter_ports::UtcTimestamp;

/// Nanoseconds in one second.
const NANOSECONDS_PER_SECOND: i128 = 1_000_000_000;

/// Seconds in one day.
const SECONDS_PER_DAY: i128 = 86_400;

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

/// The proleptic Gregorian year, month and day of `days` since 1970-01-01, for `days >= 0`
/// (H. Hinnant, "chrono-Compatible Low-Level Date Algorithms", `civil_from_days`).
fn civil_from_days(days: i128) -> (i128, i128, i128) {
    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i128::from(month <= 2);
    (year, month, day)
}
