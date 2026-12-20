//! The settings of group commit: how long a group fills, how many records it holds and how long a
//! request waits for its record (AUD-6.3, AUD-6.6).

use std::num::NonZeroUsize;
use std::ops::RangeInclusive;
use std::time::Duration;

/// The values `audit.group_commit_ms` accepts (AUD-6.3).
pub const GROUP_COMMIT_MS: RangeInclusive<u64> = 0..=100;
/// The values `audit.group_max_records` accepts (AUD-6.3).
pub const GROUP_MAX_RECORDS: RangeInclusive<u64> = 1..=4096;
/// The values `audit.confirm_timeout_ms` accepts (AUD-6.6).
pub const CONFIRM_TIMEOUT_MS: RangeInclusive<u64> = 100..=30_000;

/// The default of `audit.group_commit_ms`.
const DEFAULT_GROUP_COMMIT_MS: u64 = 5;
/// The default of `audit.group_max_records`.
const DEFAULT_GROUP_MAX_RECORDS: NonZeroUsize = match NonZeroUsize::new(256) {
    Some(records) => records,
    None => NonZeroUsize::MIN,
};
/// The default of `audit.confirm_timeout_ms`.
const DEFAULT_CONFIRM_TIMEOUT_MS: u64 = 2_000;

/// `audit.group_commit_ms`, `audit.group_max_records` and `audit.confirm_timeout_ms`, each
/// within its range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupCommit {
    delay: Duration,
    max_records: NonZeroUsize,
    confirm_timeout: Duration,
}

impl GroupCommit {
    /// The settings of `group_commit_ms`, `group_max_records` and `confirm_timeout_ms`, or
    /// `None` when one is outside its range ([`GROUP_COMMIT_MS`], [`GROUP_MAX_RECORDS`],
    /// [`CONFIRM_TIMEOUT_MS`]).
    #[must_use]
    pub fn new(
        group_commit_ms: u64,
        group_max_records: u64,
        confirm_timeout_ms: u64,
    ) -> Option<Self> {
        if !GROUP_COMMIT_MS.contains(&group_commit_ms)
            || !GROUP_MAX_RECORDS.contains(&group_max_records)
            || !CONFIRM_TIMEOUT_MS.contains(&confirm_timeout_ms)
        {
            return None;
        }
        Some(Self {
            delay: Duration::from_millis(group_commit_ms),
            max_records: usize::try_from(group_max_records)
                .ok()
                .and_then(NonZeroUsize::new)?,
            confirm_timeout: Duration::from_millis(confirm_timeout_ms),
        })
    }

    /// How long a group fills after its first record when no write is in flight.
    #[must_use]
    pub const fn delay(&self) -> Duration {
        self.delay
    }

    /// The most records a group holds.
    #[must_use]
    pub const fn max_records(&self) -> NonZeroUsize {
        self.max_records
    }

    /// The longest a request waits for its record, from the moment the record joins a group.
    #[must_use]
    pub const fn confirm_timeout(&self) -> Duration {
        self.confirm_timeout
    }
}

impl Default for GroupCommit {
    /// 5 ms, 256 records and 2000 ms.
    fn default() -> Self {
        Self {
            delay: Duration::from_millis(DEFAULT_GROUP_COMMIT_MS),
            max_records: DEFAULT_GROUP_MAX_RECORDS,
            confirm_timeout: Duration::from_millis(DEFAULT_CONFIRM_TIMEOUT_MS),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aud_6_3_the_defaults_and_the_ranges_of_the_settings() {
        assert_eq!(
            GroupCommit::new(DEFAULT_GROUP_COMMIT_MS, 256, DEFAULT_CONFIRM_TIMEOUT_MS),
            Some(GroupCommit::default())
        );
        let default = GroupCommit::default();
        assert_eq!(default.delay(), Duration::from_millis(5));
        assert_eq!(default.max_records().get(), 256);
        assert_eq!(default.confirm_timeout(), Duration::from_secs(2));
        assert!(GroupCommit::new(0, 1, 100).is_some());
        assert!(GroupCommit::new(100, 4096, 30_000).is_some());
        assert!(GroupCommit::new(101, 256, 2_000).is_none());
        assert!(GroupCommit::new(5, 0, 2_000).is_none());
        assert!(GroupCommit::new(5, 4097, 2_000).is_none());
        assert!(GroupCommit::new(5, 256, 99).is_none());
        assert!(GroupCommit::new(5, 256, 30_001).is_none());
    }
}
