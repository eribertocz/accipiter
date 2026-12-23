//! The result cache of a replica (CCH): the entries, their list of versions and the memory tier,
//! behind the interface [`ResultCache`] of `accipiter-ports`.
//!
//! An entry is the Arrow IPC stream of a result with what CCH-2.4 lists, under the key Menura
//! gives and in the partition of its engine. One counter of bytes holds everything that takes
//! memory of the cache: the entries, what is being gathered while a result is delivered, and what
//! a delivery still holds. It never exceeds the cap of the configuration.
//!
//! A replica that uses it is told of the purges and of the withdrawn publications by a
//! [`CacheKeeper`], and uses no entry while it does not know them (CCH-6, CCH-7).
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
mod entries;
mod gathering;
mod groups;
mod keeper;
mod kept;
mod marks;
mod memory;
mod metrics;
mod rules;
mod together;

use std::sync::Arc;
use std::time::Duration;

use accipiter_ports::{
    AdoptedPublication, ByteSize, CacheMark, CachedResult, Clock, DataVersions, PortFuture,
    ReadVersions, ResultCache, ResultGathering, ResultKey,
};

use gathering::{Gathering, Purpose};
use memory::Memory;
use rules::Rules;

pub use keeper::{CacheKeeper, NoPublications};
pub use marks::mark_form;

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
    max_entry: ByteSize,
    on: bool,
}

impl ReplicaCache {
    /// A cache of the sizes `sizes`, empty, whose kept publications expire by `clock`. Nobody
    /// tells it of purges and withdrawals: a replica uses [`Self::told_every`].
    #[must_use]
    pub fn new(sizes: CacheSizes, clock: Arc<dyn Clock>) -> Self {
        Self::with_rules(Some(sizes), Rules::default(), clock)
    }

    /// The cache of a replica that reads the pointer every `interval`, of the sizes `sizes`, or
    /// none, as [`Self::off`]. It uses no entry until a [`CacheKeeper`] told it of the purges and
    /// the withdrawals, nor when it was last told more than two intervals ago (CCH-6.3a, CCH-7.3).
    #[must_use]
    pub fn told_every(
        interval: Duration,
        sizes: Option<CacheSizes>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self::with_rules(sizes, Rules::told_every(interval), clock)
    }

    /// No cache: nothing is looked up nor stored, and results are gathered only for the requests
    /// that share an execution (CCH-1.7, REC-9.1b).
    #[must_use]
    pub fn off(clock: Arc<dyn Clock>) -> Self {
        Self::with_rules(None, Rules::default(), clock)
    }

    fn with_rules(sizes: Option<CacheSizes>, rules: Rules, clock: Arc<dyn Clock>) -> Self {
        let sharing = CacheSizes {
            max_entry: DEFAULT_MAX_ENTRY,
            max_memory: SHARING_MEMORY,
        };
        let CacheSizes {
            max_entry,
            max_memory,
        } = sizes.unwrap_or(sharing);
        Self {
            memory: Arc::new(Memory::new(max_memory, clock, rules)),
            max_entry,
            on: sizes.is_some(),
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
            metrics::lookup(found.is_some());
        }
        Box::pin(std::future::ready(found))
    }

    fn held(&self, key: &ResultKey) -> Option<Arc<CachedResult>> {
        self.memory.find(key)
    }

    fn gather(&self, key: &ResultKey, versions: Option<DataVersions>) -> Box<dyn ResultGathering> {
        let purpose = match versions.filter(|_| self.on) {
            Some(versions) => Purpose::Store(versions, self.memory.mark().number),
            None => Purpose::Share,
        };
        Box::new(Gathering::begin(
            Arc::clone(&self.memory),
            key.clone(),
            purpose,
            self.max_entry,
        ))
    }

    fn mark(&self) -> CacheMark {
        self.memory.mark()
    }

    fn may_share(&self, reads: &ReadVersions, began: CacheMark) -> bool {
        self.memory.may_share(reads, began)
    }
}
