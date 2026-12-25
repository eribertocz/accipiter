//! The worker processes of a lane that start at its first execution: a replica that adopted no
//! publication at start-up has none to prepare them for (EXD-4.8, API-9.2a).

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use accipiter_ports::{Clock, Lane, PrivateDirectoryCheck};

use super::{PoolDeclaration, WorkerPool};
use crate::extension_directory::ExtensionRoot;

/// What starts the processes of a lane at its first execution, and whether it did.
pub(crate) struct DeferredPool {
    lane: Lane,
    declaration: PoolDeclaration,
    directories: Arc<dyn PrivateDirectoryCheck>,
    extensions: Arc<ExtensionRoot>,
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
    /// Told when a start ended.
    ended: Condvar,
}

/// How far the start is.
#[derive(Default)]
struct State {
    pool: Option<Arc<WorkerPool>>,
    /// An execution starts them now, without the lock.
    starting: bool,
    /// The program stopped them, or stopped before they started (ADM-10.3).
    stopped: bool,
}

impl DeferredPool {
    pub(crate) fn new(
        lane: Lane,
        declaration: PoolDeclaration,
        directories: Arc<dyn PrivateDirectoryCheck>,
        extensions: Arc<ExtensionRoot>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            lane,
            declaration,
            directories,
            extensions,
            clock,
            state: Mutex::default(),
            ended: Condvar::new(),
        }
    }

    /// The pool, started now if it is not started yet; `None` when its processes do not start or
    /// the program stopped them. One execution starts them, and the others wait for it.
    pub(crate) fn pool(&self) -> Option<Arc<WorkerPool>> {
        let mut state = self.settled();
        if state.stopped || state.pool.is_some() {
            return state.pool.clone().filter(|_| !state.stopped);
        }
        state.starting = true;
        drop(state);
        let started = WorkerPool::start_in(
            self.lane.clone(),
            self.declaration.clone(),
            self.directories.as_ref(),
            &self.extensions,
            Arc::clone(&self.clock),
        );
        let mut state = self.state();
        state.starting = false;
        state.pool = started.ok().map(Arc::new);
        let pool = state.pool.clone().filter(|_| !state.stopped);
        drop(state);
        self.ended.notify_all();
        pool
    }

    /// The pool to stop, if its processes started, once no start is in progress; from now on none
    /// starts.
    pub(crate) fn stopped(&self) -> Option<Arc<WorkerPool>> {
        self.state().stopped = true;
        self.settled().pool.take()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The state, once no start is in progress.
    fn settled(&self) -> MutexGuard<'_, State> {
        let settled = self.ended.wait_while(self.state(), |state| state.starting);
        settled.unwrap_or_else(PoisonError::into_inner)
    }
}
