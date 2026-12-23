//! The tier the replicas share (CCH-3.2): encrypted entries in the work place, which the memory
//! tier is asked before.
//!
//! No lock that a request takes is held while the store is awaited (the passes have one of their
//! own), and nothing here fails a request: whatever goes wrong is a miss.

mod breaker;
mod eviction;
mod metadata;
mod name;
mod object;
mod pass;
mod reading;
mod sealing;
mod unremoved;
mod writing;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accipiter_ports::{
    ByteSize, CacheMonitor, Clock, Randomness, ResultKey, SharedStore, SharedUsage, TierCount,
};
use tokio::sync::Semaphore;

use crate::mark_reader::MarksAgain;
use crate::memory::Memory;
use breaker::Breaker;
use name::Names;
use pass::Passes;
use reading::Flight;
use unremoved::Unremoved;

pub(crate) use writing::Finished;

pub use sealing::CacheKey;

/// The most writes pending in a replica **[Default]** (CCH-3.4a).
const PENDING_WRITES: usize = 8;

/// The configuration of the shared tier (`cache.shared`, CCH-11.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SharedSettings {
    /// `max_bytes`.
    pub max_bytes: ByteSize,
    /// `max_entries`.
    pub max_entries: u64,
    /// `lookup_timeout_ms`: the wait for the store to begin to answer.
    pub lookup_timeout: Duration,
    /// `read_timeout_ms`: the wait for the complete entry.
    pub read_timeout: Duration,
}

/// What the shared tier works with.
pub struct SharedParts {
    /// The work place.
    pub store: Arc<dyn SharedStore>,
    /// The key of its entries, used for nothing else (CCH-4.1).
    pub key: CacheKey,
    /// The clock of the pauses, of the passes and of the kept publications.
    pub clock: Arc<dyn Clock>,
    /// Where the nonce of each entry comes from.
    pub randomness: Arc<dyn Randomness>,
    /// Who learns of an entry that does not verify.
    pub monitor: Arc<dyn CacheMonitor>,
    /// The versions of the engines of this replica, whose folders its passes never remove
    /// (CCH-5.4a).
    pub engine_versions: Vec<String>,
}

/// The shared tier, as one replica uses it.
pub struct SharedTier {
    memory: Arc<Memory>,
    max_entry: ByteSize,
    settings: SharedSettings,
    store: Arc<dyn SharedStore>,
    key: Arc<CacheKey>,
    names: Names,
    clock: Arc<dyn Clock>,
    randomness: Arc<dyn Randomness>,
    monitor: Arc<dyn CacheMonitor>,
    engine_versions: Vec<String>,
    breaker: Arc<Breaker>,
    /// The reads in progress, one for each key (CCH-3.5).
    flights: Mutex<HashMap<ResultKey, Flight>>,
    /// The entries that nobody may use and could not be removed (CCH-4.3, CCH-7.4).
    unremoved: Unremoved,
    /// The one opening that ends although nobody waits for it any more.
    lingering: Arc<Semaphore>,
    /// The writes that may still be pending.
    writes: Arc<Semaphore>,
    passes: Passes,
    /// Who reads the marks again; `None` for a cache that nobody tells of purges.
    marks: Option<Arc<dyn MarksAgain>>,
    /// Held while the marks are read again: once at a time, whatever the entries that ask for it.
    rereading: tokio::sync::Mutex<()>,
}

impl SharedTier {
    /// The tier of `settings` over `parts`, of entries of at most `max_entry`, that copies what
    /// it finds to `memory`. `marks` reads the marks again (CCH-7.4).
    pub(crate) fn new(
        memory: Arc<Memory>,
        max_entry: ByteSize,
        settings: SharedSettings,
        parts: SharedParts,
        marks: Option<Arc<dyn MarksAgain>>,
    ) -> Self {
        Self {
            memory,
            max_entry,
            settings,
            store: parts.store,
            names: Names::new(sealing::FORMAT, parts.key.identifier()),
            key: Arc::new(parts.key),
            breaker: Arc::new(Breaker::new(Arc::clone(&parts.clock))),
            clock: parts.clock,
            randomness: parts.randomness,
            monitor: parts.monitor,
            engine_versions: parts.engine_versions,
            flights: Mutex::default(),
            unremoved: Unremoved::default(),
            lingering: Arc::new(Semaphore::new(1)),
            writes: Arc::new(Semaphore::new(PENDING_WRITES)),
            passes: Passes::default(),
            marks,
            rereading: tokio::sync::Mutex::default(),
        }
    }

    /// Whether this replica asks the tier now (CCH-3.5a, CCH-10.1).
    #[must_use]
    pub fn is_available(&self) -> bool {
        self.breaker.is_asked()
    }

    /// What the last pass this replica knows of left, or `None` before the first one (CCH-10.1).
    #[must_use]
    pub fn count(&self) -> Option<TierCount> {
        self.passes.count()
    }

    /// What is known of the tier (CCH-10.1).
    pub(crate) fn usage(&self) -> SharedUsage {
        SharedUsage {
            counted: self.count(),
            max_bytes: self.settings.max_bytes.bytes(),
            available: self.is_available(),
        }
    }
}
