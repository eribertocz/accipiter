//! The settings of forwarding: how many records a batch holds, how long a failed batch waits
//! before it is sent again, and how long forwarding fails before its alarm opens (AUD-8.8,
//! AUD-8.9).

use std::num::NonZeroUsize;
use std::time::Duration;

/// The default of `audit.forward.batch_max_records` (AUD-8.8).
pub const DEFAULT_BATCH_MAX_RECORDS: NonZeroUsize = match NonZeroUsize::new(512) {
    Some(records) => records,
    None => NonZeroUsize::MIN,
};

/// The delay before the first retry of a failed batch (AUD-8.9).
pub(crate) const FIRST_RETRY: Duration = Duration::from_secs(1);

/// The longest delay between two retries (AUD-8.9).
pub(crate) const LAST_RETRY: Duration = Duration::from_secs(60);

/// How long forwarding goes without an accepted batch before its alarm opens (AUD-8.9).
pub(crate) const ALARM_AFTER: Duration = Duration::from_secs(300);

/// `audit.forward.batch_max_records`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForwardSettings {
    batch_max_records: NonZeroUsize,
}

impl ForwardSettings {
    /// Batches of at most `batch_max_records` records.
    #[must_use]
    pub const fn new(batch_max_records: NonZeroUsize) -> Self {
        Self { batch_max_records }
    }

    /// The most records a batch holds.
    #[must_use]
    pub const fn batch_max_records(&self) -> NonZeroUsize {
        self.batch_max_records
    }
}

impl Default for ForwardSettings {
    /// Batches of 512 records.
    fn default() -> Self {
        Self::new(DEFAULT_BATCH_MAX_RECORDS)
    }
}

/// The delay after `delay` when a batch fails again: twice as long, at most [`LAST_RETRY`].
pub(crate) fn next_retry(delay: Duration) -> Duration {
    delay.saturating_mul(2).min(LAST_RETRY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aud_8_9_the_delay_doubles_from_one_second_up_to_sixty() {
        let mut delay = FIRST_RETRY;
        let mut delays = vec![delay];
        for _ in 0..7 {
            delay = next_retry(delay);
            delays.push(delay);
        }
        let seconds: Vec<u64> = delays.iter().map(Duration::as_secs).collect();
        assert_eq!(seconds, [1, 2, 4, 8, 16, 32, 60, 60]);
        assert_eq!(ALARM_AFTER, Duration::from_secs(300));
    }

    #[test]
    fn aud_8_8_a_batch_holds_at_most_512_records_by_default() {
        assert_eq!(ForwardSettings::default().batch_max_records().get(), 512);
    }
}
