//! The check of each seal against its copy (OPS-2.12, AUD-8.3a), when `[storage.seals_copy]`
//! is declared: `seal_copy_mismatch` when both exist and their bytes differ, `seal_copy_missing`
//! when one of the two lacks a seal whose `time` is older than one seal interval by the reader's
//! clock. A seal missing from the seals place is read from the copy for the other checks.

use std::collections::BTreeMap;
use std::time::Duration;

use accipiter_ports::{Discrepancy, DiscrepancyKind, UtcTimestamp};

use super::seals::StoredSeal;

/// The copy as verification reads it: its seals, the reader's clock and the seal interval.
pub(super) struct CopiedSeals {
    pub(super) seals: BTreeMap<u64, StoredSeal>,
    pub(super) now: UtcTimestamp,
    pub(super) interval: Duration,
}

impl CopiedSeals {
    /// Every seal of `stored`, completed with the seals of the copy that `stored` lacks.
    pub(super) fn merged(&self, stored: &BTreeMap<u64, StoredSeal>) -> BTreeMap<u64, StoredSeal> {
        let mut merged = self.seals.clone();
        merged.extend(stored.iter().map(|(number, seal)| (*number, seal.clone())));
        merged
    }

    /// The discrepancy of the seal `number`, held by `stored`, the copy, or both.
    pub(super) fn discrepancy(
        &self,
        number: u64,
        stored: &BTreeMap<u64, StoredSeal>,
    ) -> Option<Discrepancy> {
        let kind = match (stored.get(&number), self.seals.get(&number)) {
            (Some(seal), Some(copy)) if seal.bytes != copy.bytes => {
                DiscrepancyKind::SealCopyMismatch
            }
            (Some(seal), None) | (None, Some(seal)) if self.is_older_than_interval(seal) => {
                DiscrepancyKind::SealCopyMissing
            }
            _ => return None,
        };
        Some(Discrepancy::Seal {
            kind,
            seal_seq: number,
        })
    }

    /// Whether the `time` of `seal` is older than one seal interval; a seal without a readable
    /// `time` is.
    fn is_older_than_interval(&self, seal: &StoredSeal) -> bool {
        let interval = i128::try_from(self.interval.as_nanos()).unwrap_or(i128::MAX);
        seal.time().is_none_or(|time| {
            self.now
                .unix_nanoseconds()
                .saturating_sub(time.unix_nanoseconds())
                > interval
        })
    }
}
