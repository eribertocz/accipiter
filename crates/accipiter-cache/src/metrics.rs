//! The metrics of the two tiers (CCH-9.1, CCH-9.3, OPS-5.4): numbers with the labels `tier` and
//! `reason`, never a key, an identity nor a table (CCH-9.2).

use accipiter_contracts::telemetry::METRIC_TARGET;

/// A tier (CCH-3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tier {
    /// That of the replica.
    Memory,
    /// That of every replica.
    Shared,
}

impl Tier {
    /// The label `tier`.
    const fn label(self) -> &'static str {
        match self {
            Self::Memory => "memory",
            Self::Shared => "shared",
        }
    }
}

/// Why an entry left a tier (CCH-5.1, CCH-5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Evicted {
    /// It was the least recently used.
    Space,
    /// No kept publication has one of its versions or, in the shared tier, nobody writes entries
    /// of its engine version, format or key any more (CCH-5.4a).
    Version,
    /// A withdrawn publication introduced one of its versions (CCH-6.1).
    Withdrawn,
    /// A purge covers it, or the marks of the purges are not known (CCH-7.3, CCH-7.4).
    Purge,
}

/// Why a result was not stored, or a stored one was not used (CCH-2.1a, CCH-3.4a, CCH-4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Discarded {
    /// It exceeds the maximum per entry.
    TooLarge,
    /// The cap leaves no room for it.
    NoRoom,
    /// Too many writes to the shared tier are pending.
    Pending,
    /// The entry did not verify.
    Corrupt,
}

/// Counts a lookup in `tier`, `hit` or miss.
pub(crate) fn lookup(tier: Tier, hit: bool) {
    if hit {
        tracing::info!(target: METRIC_TARGET, metric = "accipiter_cache_hits_total", tier = tier.label(), value = 1_u64);
    } else {
        tracing::info!(target: METRIC_TARGET, metric = "accipiter_cache_misses_total", tier = tier.label(), value = 1_u64);
    }
}

/// Counts `count` entries that left `tier` for `reason`.
pub(crate) fn evicted(tier: Tier, reason: Evicted, count: u64) {
    if count == 0 {
        return;
    }
    let reason = match reason {
        Evicted::Space => "space",
        Evicted::Version => "version",
        Evicted::Withdrawn => "withdrawn",
        Evicted::Purge => "purge",
    };
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_cache_evictions_total",
        tier = tier.label(),
        reason,
        value = count
    );
}

/// Counts a result that was not stored in `tier`, or not used from it, for `reason`.
pub(crate) fn discarded(tier: Tier, reason: Discarded) {
    let reason = match reason {
        Discarded::TooLarge => "too_large",
        Discarded::NoRoom => "no_room",
        Discarded::Pending => "pending",
        Discarded::Corrupt => "corrupt",
    };
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_cache_discarded_total",
        tier = tier.label(),
        reason,
        value = 1_u64
    );
}

/// Observes the `entries` of `tier` and the `bytes` it takes.
pub(crate) fn size(tier: Tier, entries: u64, bytes: u64) {
    tracing::info!(target: METRIC_TARGET, metric = "accipiter_cache_entries", tier = tier.label(), value = entries);
    tracing::info!(target: METRIC_TARGET, metric = "accipiter_cache_bytes", tier = tier.label(), value = bytes);
}

/// Counts a failure of the shared tier: it did not answer, or not in time.
pub(crate) fn shared_failure() {
    tracing::info!(target: METRIC_TARGET, metric = "accipiter_cache_shared_failures_total", value = 1_u64);
}
