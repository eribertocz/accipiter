//! The interface of the result cache of a replica (CCH, REC-7): what the request path looks up
//! between the plan and the execution, and what it gathers while a result passes, for the cache
//! (CCH-2.1a) and for the requests that share the execution (REC-9.1b).
//!
//! No function here returns a result to a door or to a command: only the request path, which
//! compiled the plan, holds the key (CCH-1.4). Nothing that is stored names a person
//! (CCH-2.5, CCH-8.2).

mod administration;
mod gathering;
mod key;
mod monitor;
mod result;
mod withdrawal;

use std::sync::Arc;

use crate::{AdoptedPublication, MonotonicInstant, PortFuture};

pub use administration::{
    CacheAdministration, CacheUsage, MemoryUsage, PurgeFailure, PurgeRange, Purged, SharedUsage,
    TierCount,
};
pub use gathering::ResultGathering;
pub use key::{CachePartition, DataVersion, DataVersions, ReadVersions, ResultKey};
pub use monitor::CacheMonitor;
pub use result::{CachedResult, GatheredBatch, MemoryHold, ResultFacts};
pub use withdrawal::{
    CatalogUnread, Markers, PublicationVersions, PurgeWatch, Withdrawal, WithdrawalWatch,
};

/// When an execution began, as the cache tells what came before a purge (CCH-7.4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheMark {
    /// The number of the last mark the replica knew. No clock takes part in it.
    pub number: u64,
    /// The instant, for a replica that can no longer read the marks (CCH-7.4b); `None` for a
    /// cache without purges.
    pub began: Option<MonotonicInstant>,
}

/// The result cache of a replica.
pub trait ResultCache: Send + Sync {
    /// Whether results are looked up and stored (CCH-1.7). A cache that is off still gathers, so
    /// that identical requests share one execution (REC-9.1b).
    fn is_on(&self) -> bool;

    /// Takes note that a request pinned `publication`: its versions are those of a kept
    /// publication until its rollback window ends (CCH-5.2).
    fn pinned(&self, publication: &AdoptedPublication);

    /// The result stored under `key`, unchanged (CCH-1.3, REC-7.1). Any failure of the cache is a
    /// miss, no answer included: an implementation that waits for a service stops waiting by
    /// itself and misses (REC-7.4).
    fn find<'a>(&'a self, key: &'a ResultKey) -> PortFuture<'a, Option<Arc<CachedResult>>>;

    /// The result stored under `key` in the memory of the replica, without waiting and without
    /// counting a lookup: what a request asks again when it is about to execute, because the
    /// execution of another may have ended after its lookup.
    fn held(&self, key: &ResultKey) -> Option<Arc<CachedResult>>;

    /// Begins to gather the result of an execution under `key`, to be stored with the list of
    /// versions `versions`; without it the result is shared and never stored (CCH-2.1, CCH-2.4c).
    fn gather(&self, key: &ResultKey, versions: Option<DataVersions>) -> Box<dyn ResultGathering>;

    /// The mark an execution that begins now begins at.
    fn mark(&self) -> CacheMark {
        CacheMark::default()
    }

    /// Whether a request that arrives now may share an execution that began at `began` and reads
    /// `reads` (REC-9.1a): not after a purge that covers it, nor when a withdrawn publication
    /// introduced one of its versions. A cache without purges nor withdrawals keeps this default.
    fn may_share(&self, reads: &ReadVersions, began: CacheMark) -> bool {
        let _ = (reads, began);
        true
    }
}
