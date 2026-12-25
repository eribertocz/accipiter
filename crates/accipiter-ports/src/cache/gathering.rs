//! The gathering of one result while it passes.

use std::sync::Arc;

use arrow::array::RecordBatch;

use super::{CachedResult, GatheredBatch, ResultFacts};

/// The gathering of the batches of one execution, in order. Dropping it frees what it gathered:
/// an execution that failed or was cancelled stores nothing (CCH-2.2).
pub trait ResultGathering: Send {
    /// Gathers `batch`, of `bytes` bytes as LIM-6.2 counts them, and gives it back over the memory
    /// of the cache. `None` when the result exceeds the maximum per entry or the memory has no
    /// room for it: what was gathered is dropped, and every later call answers `None`
    /// (CCH-2.1a).
    fn add(&mut self, batch: &RecordBatch, bytes: u64) -> Option<GatheredBatch>;

    /// Ends the gathering of a result that is complete, passed the schema check and kept its
    /// version guarantee, and stores it when it can be stored (CCH-2.1). The result, or `None`
    /// when what was gathered was dropped.
    fn finish(self: Box<Self>, facts: ResultFacts) -> Option<Arc<CachedResult>>;
}
