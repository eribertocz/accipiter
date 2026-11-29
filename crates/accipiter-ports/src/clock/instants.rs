//! The two kinds of instant a clock gives: UTC timestamps and monotonic instants.

use std::time::Duration;

/// An instant in UTC, as the signed number of nanoseconds since the Unix epoch
/// (1970-01-01T00:00:00Z), leap seconds not counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UtcTimestamp {
    unix_nanoseconds: i128,
}

impl UtcTimestamp {
    /// Builds the instant that lies `unix_nanoseconds` after the Unix epoch, or before it when
    /// negative.
    #[must_use]
    pub const fn from_unix_nanoseconds(unix_nanoseconds: i128) -> Self {
        Self { unix_nanoseconds }
    }

    /// Returns the signed number of nanoseconds since the Unix epoch.
    #[must_use]
    pub const fn unix_nanoseconds(self) -> i128 {
        self.unix_nanoseconds
    }
}

/// An instant of a monotonic clock, as the time elapsed since the origin of that clock.
///
/// Only instants of the same clock are comparable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MonotonicInstant {
    since_origin: Duration,
}

impl MonotonicInstant {
    /// Builds the instant that lies `since_origin` after the origin of its clock.
    #[must_use]
    pub const fn from_origin(since_origin: Duration) -> Self {
        Self { since_origin }
    }

    /// Returns the time elapsed since the origin of the clock.
    #[must_use]
    pub const fn since_origin(self) -> Duration {
        self.since_origin
    }

    /// Returns the time elapsed from `earlier` to `self`, or zero when `earlier` is later.
    #[must_use]
    pub fn duration_since(self, earlier: Self) -> Duration {
        self.since_origin.saturating_sub(earlier.since_origin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eng_4_2_duration_between_monotonic_instants() {
        let earlier = MonotonicInstant::from_origin(Duration::from_millis(5));
        let later = MonotonicInstant::from_origin(Duration::from_millis(12));
        assert_eq!(later.duration_since(earlier), Duration::from_millis(7));
        assert_eq!(earlier.duration_since(later), Duration::ZERO);
    }

    #[test]
    fn eng_4_2_utc_timestamp_keeps_its_nanoseconds() {
        let instant = UtcTimestamp::from_unix_nanoseconds(-1_500_000_001);
        assert_eq!(instant.unix_nanoseconds(), -1_500_000_001);
    }
}
