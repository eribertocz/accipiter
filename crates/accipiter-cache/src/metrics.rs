//! The metrics of the memory tier (CCH-9.1, CCH-9.3, OPS-5.4): numbers with the labels `tier` and
//! `reason`, never a key, an identity nor a table (CCH-9.2).

use accipiter_contracts::telemetry::METRIC_TARGET;

/// The label `tier` of the memory tier.
const MEMORY: &str = "memory";

/// Why an entry left the memory tier (CCH-5.1, CCH-5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Evicted {
    /// It was the least recently used.
    Space,
    /// No kept publication has one of its versions.
    Version,
    /// A withdrawn publication introduced one of its versions (CCH-6.1).
    Withdrawn,
    /// A purge covers it, or the marks of the purges are not known (CCH-7.3, CCH-7.4).
    Purge,
}

/// Why a result was not stored (CCH-2.1a).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Discarded {
    /// It exceeds the maximum per entry.
    TooLarge,
    /// The cap leaves no room for it.
    NoRoom,
}

/// Counts a lookup, `hit` or miss.
pub(crate) fn lookup(hit: bool) {
    if hit {
        tracing::info!(target: METRIC_TARGET, metric = "accipiter_cache_hits_total", tier = MEMORY, value = 1_u64);
    } else {
        tracing::info!(target: METRIC_TARGET, metric = "accipiter_cache_misses_total", tier = MEMORY, value = 1_u64);
    }
}

/// Counts `count` entries that left for `reason`.
pub(crate) fn evicted(reason: Evicted, count: u64) {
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
        tier = MEMORY,
        reason,
        value = count
    );
}

/// Counts a result that was not stored for `reason`.
pub(crate) fn discarded(reason: Discarded) {
    let reason = match reason {
        Discarded::TooLarge => "too_large",
        Discarded::NoRoom => "no_room",
    };
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_cache_discarded_total",
        tier = MEMORY,
        reason,
        value = 1_u64
    );
}

/// Observes the `entries` of the tier and the `bytes` it takes.
pub(crate) fn size(entries: u64, bytes: u64) {
    tracing::info!(target: METRIC_TARGET, metric = "accipiter_cache_entries", tier = MEMORY, value = entries);
    tracing::info!(target: METRIC_TARGET, metric = "accipiter_cache_bytes", tier = MEMORY, value = bytes);
}
