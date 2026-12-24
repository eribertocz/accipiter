//! The executor of the request path (`Executor` of `accipiter-ports`): a thin adapter over the
//! [`WorkerPool`] of one lane (REC-8.1, REC-8.7).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::{
    Clock, EngineDetail, Execution, ExecutionFailure, Executor, PrivateDirectoryCheck,
};
use arrow::array::RecordBatch;

use crate::engine::EXPECTED_ENGINE_VERSION;
use crate::failure::{ExecutionError, FailureCode};
use crate::plan::ExecutablePlan;
use crate::pool::{PoolDeclaration, WorkerPool};
use crate::publication::{Publication, SourceKeys};
use crate::request::ExecutionRequest;

/// The dialect of the plans this executor runs.
const DIALECT: &str = "duckdb";

/// The `DuckDB` executor of one lane, over its worker processes. Each execution reads the
/// publication its request pinned, whichever adopted publication it is (EXD-4.8, PRI-8).
#[derive(Debug)]
pub struct PoolExecutor {
    pool: Lane,
    data_sources: BTreeSet<String>,
    keys: Arc<dyn SourceKeys>,
}

/// The worker processes of the lane: started, or started at the first execution.
enum Lane {
    Started(Arc<WorkerPool>),
    /// Boxed: a lane is as small as its other variant on every platform.
    Deferred(Box<DeferredPool>),
}

/// What starts the worker processes of a lane at its first execution, and whether it did.
struct DeferredPool {
    declaration: PoolDeclaration,
    directories: Arc<dyn PrivateDirectoryCheck>,
    clock: Arc<dyn Clock>,
    state: Mutex<Deferred>,
}

impl std::fmt::Debug for Lane {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Started(_) => "Lane::Started",
            Self::Deferred(_) => "Lane::Deferred",
        })
    }
}

impl Lane {
    /// The pool, started now if it was deferred and is not started yet.
    ///
    /// # Errors
    ///
    /// `ACC_EXD_WORKER_LOST` when the processes do not start, or the program stopped them.
    fn pool(&self) -> Result<Arc<WorkerPool>, ExecutionFailure> {
        match self {
            Self::Started(pool) => Ok(Arc::clone(pool)),
            Self::Deferred(deferred) => deferred.pool(),
        }
    }

    /// The pool to stop, if its processes started; from now on none starts.
    fn stopped(&self) -> Option<Arc<WorkerPool>> {
        match self {
            Self::Started(pool) => Some(Arc::clone(pool)),
            Self::Deferred(deferred) => {
                let mut state = deferred
                    .state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                match std::mem::replace(&mut *state, Deferred::Stopped) {
                    Deferred::Started(pool) => Some(pool),
                    Deferred::NotStarted | Deferred::Stopped => None,
                }
            }
        }
    }
}

impl DeferredPool {
    /// The pool, started now if it is not started yet.
    ///
    /// # Errors
    ///
    /// `ACC_EXD_WORKER_LOST` when the processes do not start, or the program stopped them.
    fn pool(&self) -> Result<Arc<WorkerPool>, ExecutionFailure> {
        let lost = ExecutionFailure::Accipiter(ErrorCode::ExdWorkerLost);
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        match &*state {
            Deferred::Started(pool) => return Ok(Arc::clone(pool)),
            Deferred::Stopped => return Err(lost),
            Deferred::NotStarted => {}
        }
        let pool = WorkerPool::start(
            self.declaration.clone(),
            self.directories.as_ref(),
            Arc::clone(&self.clock),
        )
        .map(Arc::new)
        .map_err(|_| lost)?;
        *state = Deferred::Started(Arc::clone(&pool));
        Ok(pool)
    }
}

/// The state of the deferred worker processes of a lane.
enum Deferred {
    /// No execution started them yet.
    NotStarted,
    /// They serve.
    Started(Arc<WorkerPool>),
    /// The program stopped them, or stopped before they started (ADM-10.3).
    Stopped,
}

impl PoolExecutor {
    /// The executor that runs, in the processes of `pool`, the plans over one of
    /// `data_sources`, reading the tables of the pinned publication with the keys of `keys`.
    #[must_use]
    pub const fn new(
        pool: Arc<WorkerPool>,
        data_sources: BTreeSet<String>,
        keys: Arc<dyn SourceKeys>,
    ) -> Self {
        Self {
            pool: Lane::Started(pool),
            data_sources,
            keys,
        }
    }

    /// The executor whose worker processes, of `declaration`, start at its first execution,
    /// with their private directories created by `directories`: a replica that adopted no
    /// publication at start-up serves the publications it adopts later (EXD-4.8).
    #[must_use]
    pub fn deferred(
        declaration: PoolDeclaration,
        directories: Arc<dyn PrivateDirectoryCheck>,
        clock: Arc<dyn Clock>,
        data_sources: BTreeSet<String>,
        keys: Arc<dyn SourceKeys>,
    ) -> Self {
        Self {
            pool: Lane::Deferred(Box::new(DeferredPool {
                declaration,
                directories,
                clock,
                state: Mutex::new(Deferred::NotStarted),
            })),
            data_sources,
            keys,
        }
    }

    /// Stops the worker processes and returns once none is left; an execution still running is
    /// cancelled, and a later one fails with `ACC_EXD_WORKER_LOST` (ADM-10.3).
    pub fn stop(&self) {
        if let Some(pool) = self.pool.stopped() {
            pool.stop();
        }
    }
}

impl Executor for PoolExecutor {
    fn serves(&self, dialect: &str, data_source: &str) -> bool {
        dialect == self.dialect() && self.data_sources.contains(data_source)
    }

    fn dialect(&self) -> &str {
        DIALECT
    }

    fn engine_version(&self) -> &str {
        EXPECTED_ENGINE_VERSION
    }

    fn execute(
        &self,
        execution: &Execution<'_>,
        deliver: &mut dyn FnMut(RecordBatch),
    ) -> Result<(), ExecutionFailure> {
        let pinned = execution.publication;
        let publication = pinned
            .manifest()
            .map(|manifest| Publication::from_manifest(pinned.manifest_id().as_str(), manifest))
            .ok_or(ExecutionFailure::Accipiter(ErrorCode::Internal))?;
        let plan = ExecutablePlan::from_json(execution.plan.document.bytes())
            .map_err(|_| ExecutionFailure::ResultSchemaMismatch)?;
        let request = ExecutionRequest {
            plan: &plan,
            publication: &publication,
            limits: execution.limits,
            cancellation: execution.cancellation,
            keys: self.keys.as_ref(),
        };
        self.pool
            .pool()?
            .execute(&request, deliver)
            .map_err(|error| failure(&error))
    }
}

/// The failure of the request path for `error`; the message of the engine goes only to the
/// technical log (ERR-1.6).
fn failure(error: &ExecutionError) -> ExecutionFailure {
    let detail = error
        .engine_message()
        .map(|message| EngineDetail::new(message.restricted_detail().to_owned()));
    match (error.code(), detail) {
        (Some(FailureCode::Accipiter(code)), Some(detail)) => {
            ExecutionFailure::Engine { code, detail }
        }
        (Some(FailureCode::Accipiter(code)), None) => ExecutionFailure::Accipiter(code),
        (Some(FailureCode::Execution(code)), _) => ExecutionFailure::Execution(code),
        (Some(FailureCode::Runtime(code)), _) => ExecutionFailure::Runtime(code.text().to_owned()),
        (None, _) if *error == ExecutionError::Cancelled => ExecutionFailure::Cancelled,
        (None, _) => ExecutionFailure::ResultSchemaMismatch,
    }
}

#[cfg(test)]
mod tests {
    use accipiter_contracts::codes::ExecutionCode;

    use super::*;
    use crate::failure::RuntimeCode;

    #[test]
    fn rec_8_3_rows_and_time_over_their_limits_are_rexe_01_and_rexe_02() {
        assert_eq!(
            failure(&ExecutionError::RowsExceeded),
            ExecutionFailure::Execution(ExecutionCode::ResultRowsExceeded)
        );
        assert_eq!(
            failure(&ExecutionError::TimeExceeded),
            ExecutionFailure::Execution(ExecutionCode::TimeLimitExceeded)
        );
    }

    #[test]
    fn rec_8_7_the_failures_of_the_executor_keep_their_codes() {
        assert_eq!(
            failure(&ExecutionError::SourceUnavailable),
            ExecutionFailure::Accipiter(ErrorCode::ExdSourceUnavailable)
        );
        assert_eq!(
            failure(&ExecutionError::Cancelled),
            ExecutionFailure::Cancelled
        );
        assert_eq!(
            failure(&ExecutionError::ResultSchemaMismatch),
            ExecutionFailure::ResultSchemaMismatch
        );
        let runtime = RuntimeCode::of_raised_message("RDER-01: x").unwrap();
        assert_eq!(
            failure(&ExecutionError::Runtime(runtime)),
            ExecutionFailure::Runtime("RDER-01".to_owned())
        );
    }
}
