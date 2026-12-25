//! The result cache of a replica of the tests, off, in memory or shared (CCH-1.7, CCH-4).

use std::sync::Arc;
use std::time::Duration;

use accipiter_cache::{CacheKey, CacheSizes, ReplicaCache, SharedParts, SharedSettings};
use accipiter_ports::{ByteSize, CacheMonitor, PortFuture, SystemClock, SystemRandomness};
use accipiter_storage::places::WorkPlace;

/// The cache of a replica.
#[derive(Clone, Copy)]
pub(super) enum Cached {
    /// None.
    Off,
    /// In its memory, of 64 MiB.
    Memory,
    /// As [`Cached::Memory`], and in the shared tier of this work place.
    Shared(&'static WorkPlace),
}

/// Nobody records an entry that does not verify.
struct Unheard;

impl CacheMonitor for Unheard {
    fn entry_corrupt(&self) -> PortFuture<'_, ()> {
        Box::pin(std::future::ready(()))
    }
}

/// The cache `cached`.
pub(super) fn result_cache(cached: Cached) -> Arc<ReplicaCache> {
    let clock = Arc::new(SystemClock::new());
    let sizes = CacheSizes {
        max_entry: ByteSize::new(1 << 20),
        max_memory: ByteSize::new(64 << 20),
    };
    let work = match cached {
        Cached::Off => return Arc::new(ReplicaCache::off(clock)),
        Cached::Memory => return Arc::new(ReplicaCache::new(sizes, clock)),
        Cached::Shared(work) => work,
    };
    // The limits are wide: a loaded machine is not a store that fails.
    let settings = SharedSettings {
        max_bytes: ByteSize::new(64 << 20),
        max_entries: 1_000,
        lookup_timeout: Duration::from_secs(10),
        read_timeout: Duration::from_secs(10),
    };
    let parts = SharedParts {
        store: Arc::new(work),
        key: CacheKey::new(&[0x43; 32]).unwrap(),
        clock,
        randomness: Arc::new(SystemRandomness::new()),
        monitor: Arc::new(Unheard),
        engine_versions: Vec::new(),
    };
    Arc::new(ReplicaCache::with_shared(sizes, settings, parts))
}
