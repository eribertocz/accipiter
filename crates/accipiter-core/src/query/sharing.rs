//! What the identical requests of a replica share: the cache of its results (REC-7) and the
//! executions in progress (REC-9).
//!
//! A request that finds nothing in the cache joins the execution in progress of the same key and
//! limits, or begins one. The request that began it receives the batches as they are computed;
//! those that joined receive the complete result when it ends. Each passes through its own
//! stages: only the execution is common.

mod bytes;
mod execution;
mod lookup;
mod running;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use accipiter_ports::{
    ByteSize, CacheMark, CachedResult, DataVersions, ExecutionLimits, ManifestId, ResultCache,
    ResultKey,
};

pub(super) use execution::{Computed, Failure, Order, Passed, PassedBatch, begin};
pub(super) use lookup::{LookedUp, look_up};
use running::Running;
pub(super) use running::{Participation, Turn, Waited, Waiting};

/// The cache of a replica, if it has one, and its executions in progress.
#[derive(Default)]
pub(super) struct Sharing {
    cache: Option<Arc<dyn ResultCache>>,
    executions: Executions,
}

/// What a request can share: the place of its result, and the versions it reads when they are
/// known (CCH-2.4c).
#[derive(Debug, Clone)]
pub(super) struct Shareable {
    pub(super) key: ResultKey,
    /// The publication the request pinned.
    pub(super) publication: ManifestId,
    pub(super) versions: Option<DataVersions>,
}

/// What an execution in progress is found by: the key, and the limits that would decide its answer
/// (REC-9.1a).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ExecutionKey {
    result: ResultKey,
    timeout: Duration,
    max_rows: u64,
    max_bytes: ByteSize,
}

/// The executions in progress that a request may join.
#[derive(Default)]
struct Executions(Mutex<HashMap<ExecutionKey, Arc<Running>>>);

/// How a request obtains its result.
pub(super) enum Joined {
    /// The execution of another ended after the lookup and its result is in the memory of the
    /// cache.
    Stored(Arc<CachedResult>),
    /// It waits for the execution another request began.
    Waiting(Participation, Waiting),
    /// It begins an execution.
    First(Participation),
}

impl Sharing {
    /// Over `cache`, which gathers what is shared.
    pub(super) fn over(cache: Arc<dyn ResultCache>) -> Self {
        Self {
            cache: Some(cache),
            executions: Executions::default(),
        }
    }

    /// The cache.
    pub(super) const fn cache(&self) -> Option<&Arc<dyn ResultCache>> {
        self.cache.as_ref()
    }

    /// How a request of `shareable` and `limits` obtains its result. The cache is asked and the
    /// execution is registered in one step, so that no request begins one that just ended.
    pub(super) fn join(
        self: &Arc<Self>,
        shareable: Option<&Shareable>,
        limits: &ExecutionLimits,
    ) -> Joined {
        let (Some(cache), Some(shareable)) = (&self.cache, shareable) else {
            return Joined::First(self.alone());
        };
        let key = ExecutionKey {
            result: shareable.key.clone(),
            timeout: limits.timeout(),
            max_rows: limits.max_rows(),
            max_bytes: limits.max_result_bytes(),
        };
        let mut executions = self.executions();
        let versions = shareable.versions.as_ref();
        if let Some(running) = executions.get(&key)
            && cache.may_share(versions, running.began)
        {
            let waiting = running.wait(shareable.publication.clone());
            let participation = Participation::new(self, Some(key), Arc::clone(running));
            return Joined::Waiting(participation, waiting);
        }
        if let Some(stored) = cache.is_on().then(|| cache.held(&shareable.key)).flatten() {
            return Joined::Stored(stored);
        }
        let running = Arc::new(Running::began_at(cache.mark()));
        executions.insert(key.clone(), Arc::clone(&running));
        Joined::First(Participation::new(self, Some(key), running))
    }

    /// An execution of one request, which no other joins.
    pub(super) fn alone(self: &Arc<Self>) -> Participation {
        let running = Arc::new(Running::began_at(CacheMark::default()));
        Participation::new(self, None, running)
    }

    /// Lets nobody else join `running`.
    fn close(&self, key: Option<&ExecutionKey>, running: &Arc<Running>) {
        if let Some(key) = key {
            self.executions().remove_running(key, running);
        }
    }

    fn executions(&self) -> MutexGuard<'_, HashMap<ExecutionKey, Arc<Running>>> {
        let executions = self.executions.0.lock();
        executions.unwrap_or_else(PoisonError::into_inner)
    }
}

/// Removing one execution, and no other that took its place.
trait RemoveRunning {
    /// Removes the execution of `key` if it is `running`.
    fn remove_running(&mut self, key: &ExecutionKey, running: &Arc<Running>);
}

impl RemoveRunning for HashMap<ExecutionKey, Arc<Running>> {
    fn remove_running(&mut self, key: &ExecutionKey, running: &Arc<Running>) {
        if self
            .get(key)
            .is_some_and(|found| Arc::ptr_eq(found, running))
        {
            self.remove(key);
        }
    }
}
