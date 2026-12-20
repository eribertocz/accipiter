//! The settings of sealing: how often a seal is issued and how late it may be before the
//! replica stops serving (AUD-7.1, AUD-7.4).

use std::num::NonZeroU64;
use std::time::Duration;

/// The default of `audit.seal_interval_seconds` (AUD-7.1).
const DEFAULT_INTERVAL_SECONDS: NonZeroU64 = match NonZeroU64::new(60) {
    Some(seconds) => seconds,
    None => NonZeroU64::MIN,
};
/// The default of `audit.seal_max_delay_seconds` (AUD-7.4).
const DEFAULT_MAX_DELAY_SECONDS: NonZeroU64 = match NonZeroU64::new(3_600) {
    Some(seconds) => seconds,
    None => NonZeroU64::MIN,
};

/// `audit.seal_interval_seconds` and `audit.seal_max_delay_seconds`, each a whole number of
/// seconds of at least 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SealSettings {
    interval: NonZeroU64,
    max_delay: NonZeroU64,
}

impl SealSettings {
    /// The settings of `seal_interval_seconds` and `seal_max_delay_seconds`.
    #[must_use]
    pub const fn new(interval_seconds: NonZeroU64, max_delay_seconds: NonZeroU64) -> Self {
        Self {
            interval: interval_seconds,
            max_delay: max_delay_seconds,
        }
    }

    /// `audit.seal_interval_seconds`.
    #[must_use]
    pub const fn interval_seconds(&self) -> NonZeroU64 {
        self.interval
    }

    /// `audit.seal_max_delay_seconds`.
    #[must_use]
    pub const fn max_delay_seconds(&self) -> NonZeroU64 {
        self.max_delay
    }

    /// How often a seal is issued.
    #[must_use]
    pub const fn interval(&self) -> Duration {
        Duration::from_secs(self.interval.get())
    }

    /// How long after the last stored seal the replica keeps serving (AUD-7.4).
    #[must_use]
    pub const fn max_delay(&self) -> Duration {
        Duration::from_secs(self.max_delay.get())
    }
}

impl Default for SealSettings {
    /// 60 seconds and 3600 seconds.
    fn default() -> Self {
        Self::new(DEFAULT_INTERVAL_SECONDS, DEFAULT_MAX_DELAY_SECONDS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aud_7_1_aud_7_4_the_defaults_are_one_minute_and_one_hour() {
        let settings = SealSettings::default();
        assert_eq!(settings.interval(), Duration::from_secs(60));
        assert_eq!(settings.max_delay(), Duration::from_secs(3_600));
    }
}
