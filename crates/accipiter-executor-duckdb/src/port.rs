//! The executor of the request path (`Executor` of `accipiter-ports`): a thin adapter over the
//! [`WorkerPool`] of one lane (REC-8.1, REC-8.7).

use std::collections::BTreeSet;
use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::{EngineDetail, Execution, ExecutionFailure, Executor};
use arrow::array::RecordBatch;

use crate::engine::EXPECTED_ENGINE_VERSION;
use crate::failure::{ExecutionError, FailureCode};
use crate::plan::ExecutablePlan;
use crate::pool::WorkerPool;
use crate::publication::{Publication, SourceKeys};
use crate::request::ExecutionRequest;

/// The dialect of the plans this executor runs.
const DIALECT: &str = "duckdb";

/// The `DuckDB` executor of one lane, over its worker processes. Each execution reads the
/// publication its request pinned, whichever adopted publication it is (EXD-4.8, PRI-8).
#[derive(Debug)]
pub struct PoolExecutor {
    pool: Arc<WorkerPool>,
    data_sources: BTreeSet<String>,
    keys: Arc<dyn SourceKeys>,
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
            pool,
            data_sources,
            keys,
        }
    }
}

impl Executor for PoolExecutor {
    fn serves(&self, dialect: &str, data_source: &str) -> bool {
        dialect == DIALECT && self.data_sources.contains(data_source)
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
            .and_then(|manifest| {
                Publication::from_manifest(pinned.manifest_id().as_str(), manifest)
            })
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
