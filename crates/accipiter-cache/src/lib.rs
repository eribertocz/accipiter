//! The result cache of a replica (CCH): the entries, their list of versions, the memory tier and
//! the tier the replicas share, behind the interface [`ResultCache`] of `accipiter-ports`.
//!
//! An entry is the Arrow IPC stream of a result with what CCH-2.4 lists, under the key Menura
//! gives and in the partition of its engine. One counter of bytes holds everything that takes
//! memory of the cache: the entries, what is being gathered while a result is delivered, and what
//! a delivery still holds. It never exceeds the cap of the configuration.
//!
//! The same component gathers the result of an execution for the identical requests that wait for
//! it (REC-9.1b), also when the cache is off (CCH-1.7):
//!
//! ```
//! use std::sync::Arc;
//!
//! use accipiter_cache::ReplicaCache;
//! use accipiter_ports::{ResultCache, TestClock, UtcTimestamp};
//!
//! let clock = Arc::new(TestClock::new(UtcTimestamp::from_unix_nanoseconds(0)));
//! let cache = ReplicaCache::off(clock);
//! assert!(!cache.is_on());
//! assert_eq!(cache.bytes(), 0);
//! ```

#![forbid(unsafe_code)]

mod budget;
mod gathering;
mod kept;
mod memory;
mod metrics;
mod shared;

use std::sync::Arc;

use accipiter_ports::{
    AdoptedPublication, ByteSize, CachedResult, Clock, DataVersions, PortFuture, ResultCache,
    ResultGathering, ResultKey,
};

use gathering::{Gathering, Purpose, Storing};
use memory::Memory;
use metrics::Tier;

pub use shared::{CacheKey, SharedParts, SharedSettings, SharedTier, TierCount};

/// The maximum per entry, and per shared result without a cache, 64 MiB **[Default]** (CCH-2.3,
/// REC-9.1b).
pub const DEFAULT_MAX_ENTRY: ByteSize = ByteSize::new(64 << 20);

/// The memory that the results gathered to be shared take at most without a cache: four of the
/// greatest. Nothing stays in it once the requests that share a result ended.
const SHARING_MEMORY: ByteSize = ByteSize::new(4 * DEFAULT_MAX_ENTRY.bytes());

/// The sizes of the configuration of the cache (CCH-2.3, CCH-3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CacheSizes {
    /// `cache.max_entry_bytes`.
    pub max_entry: ByteSize,
    /// `cache.memory.max_bytes`.
    pub max_memory: ByteSize,
}

/// The cache of one replica.
pub struct ReplicaCache {
    memory: Arc<Memory>,
    shared: Option<Arc<SharedTier>>,
    max_entry: ByteSize,
    on: bool,
}

impl ReplicaCache {
    /// A cache of the sizes `sizes`, empty, whose kept publications expire by `clock`.
    #[must_use]
    pub fn new(sizes: CacheSizes, clock: Arc<dyn Clock>) -> Self {
        Self {
            memory: Arc::new(Memory::new(sizes.max_memory, clock)),
            shared: None,
            max_entry: sizes.max_entry,
            on: true,
        }
    }

    /// As [`Self::new`], with the shared tier of `settings` over `parts` (CCH-3.2). It is read and
    /// written only from a Tokio runtime with time, and keeps its size only while
    /// [`SharedTier::keep_size`] runs.
    #[must_use]
    pub fn with_shared(sizes: CacheSizes, settings: SharedSettings, parts: SharedParts) -> Self {
        let mut cache = Self::new(sizes, Arc::clone(&parts.clock));
        let memory = Arc::clone(&cache.memory);
        let shared = SharedTier::new(memory, sizes.max_entry, settings, parts);
        cache.shared = Some(Arc::new(shared));
        cache
    }

    /// The shared tier, if there is one.
    #[must_use]
    pub const fn shared(&self) -> Option<&Arc<SharedTier>> {
        self.shared.as_ref()
    }

    /// No cache: nothing is looked up nor stored, and results are gathered only for the requests
    /// that share an execution (CCH-1.7, REC-9.1b).
    #[must_use]
    pub fn off(clock: Arc<dyn Clock>) -> Self {
        Self {
            memory: Arc::new(Memory::new(SHARING_MEMORY, clock)),
            shared: None,
            max_entry: DEFAULT_MAX_ENTRY,
            on: false,
        }
    }

    /// Removes every entry of the memory tier (CCH-1.1). A delivery in progress goes on.
    pub fn clear(&self) {
        self.memory.clear();
    }

    /// The entries of the memory tier.
    #[must_use]
    pub fn entries(&self) -> usize {
        self.memory.entries()
    }

    /// The bytes everything that takes memory of the cache takes now.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.memory.bytes()
    }
}

impl ResultCache for ReplicaCache {
    fn is_on(&self) -> bool {
        self.on
    }

    fn pinned(&self, publication: &AdoptedPublication) {
        if self.on {
            self.memory.pinned(publication);
        }
    }

    fn find<'a>(&'a self, key: &'a ResultKey) -> PortFuture<'a, Option<Arc<CachedResult>>> {
        let found = self.held(key);
        if self.on {
            metrics::lookup(Tier::Memory, found.is_some());
        }
        match &self.shared {
            Some(shared) if found.is_none() => Box::pin(shared.find(key, self.mark())),
            _ => Box::pin(std::future::ready(found)),
        }
    }

    fn held(&self, key: &ResultKey) -> Option<Arc<CachedResult>> {
        self.memory.find(key)
    }

    fn gather(&self, key: &ResultKey, versions: Option<DataVersions>) -> Box<dyn ResultGathering> {
        let purpose = match versions.filter(|_| self.on) {
            Some(versions) => Purpose::Store(Storing {
                versions,
                mark: self.mark(),
                shared: self.shared.clone(),
            }),
            None => Purpose::Share,
        };
        Box::new(Gathering::begin(
            Arc::clone(&self.memory),
            key.clone(),
            purpose,
            self.max_entry,
        ))
    }
}
