//! The interface of an executor: one compiled plan run in its data store (REC-8). Nothing here
//! names an engine (ENG-1.5).

mod failure;

use arrow::array::RecordBatch;

use crate::{AdoptedPublication, Cancellation, CompiledPlan, ExecutionLimits, Lane};

pub use failure::{EngineDetail, ExecutionFailure};

/// One execution, as the request path asks for it.
#[derive(Debug, Clone, Copy)]
pub struct Execution<'a> {
    /// The plan, whose SQL and parameters go to the data store unchanged (REC-1.3).
    pub plan: &'a CompiledPlan,
    /// The pinned publication (REC-5.2).
    pub publication: &'a AdoptedPublication,
    /// The effective limits (REC-8.2).
    pub limits: &'a ExecutionLimits,
    /// Its cancellation (REC-12.1).
    pub cancellation: &'a Cancellation,
}

/// Runs plans in one data store.
pub trait Executor: Send + Sync {
    /// Whether it runs plans of `dialect` over `data_source` (REC-8.1).
    fn serves(&self, dialect: &str, data_source: &str) -> bool;

    /// Whether it runs the queries of `lane`: the worker processes of a lane are its own
    /// (LIM-2.5). An executor without lanes runs those of all.
    fn runs_in(&self, lane: &Lane) -> bool {
        let _ = lane;
        true
    }

    /// The dialect of the plans it runs.
    fn dialect(&self) -> &str;

    /// The version of its engine, which the receipt states.
    fn engine_version(&self) -> &str;

    /// Runs `execution`, handing each Arrow batch of the result to `deliver` as it arrives,
    /// with the types of the plan. It blocks until the execution ends.
    ///
    /// # Errors
    ///
    /// [`ExecutionFailure`]: the batches already delivered are then not a result (REC-1.4).
    fn execute(
        &self,
        execution: &Execution<'_>,
        deliver: &mut dyn FnMut(RecordBatch),
    ) -> Result<(), ExecutionFailure>;
}
