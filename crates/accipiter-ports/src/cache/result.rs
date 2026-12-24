//! A complete result, as the cache holds it and as the requests that share it receive it.

use std::fmt;
use std::sync::Arc;

use arrow::array::RecordBatch;

use crate::UtcTimestamp;

/// What is known of a complete result apart from its rows (CCH-2.4, CCH-2.4a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultFacts {
    /// Its rows.
    pub rows: u64,
    /// Its bytes, as LIM-6.2 counts them.
    pub bytes: u64,
    /// Its fingerprint (RCP-3).
    pub fingerprint: String,
    /// When the executor delivered its last batch (RCP-2.2).
    pub computed_at: UtcTimestamp,
    /// The `plan_hash` of the plan that computed it.
    pub plan_hash: String,
}

/// Keeps the memory of a gathered batch counted in the cap of the cache until its last clone is
/// dropped (CCH-2.1a, CCH-3.1).
#[derive(Clone)]
pub struct MemoryHold(Arc<Held>);

/// What a hold keeps.
type Held = dyn Send + Sync;

impl MemoryHold {
    /// Holds `held` until the last clone is dropped.
    #[must_use]
    pub fn new(held: impl Send + Sync + 'static) -> Self {
        Self(Arc::new(held))
    }

    /// Whether another clone holds the same memory.
    #[must_use]
    pub fn is_shared(&self) -> bool {
        Arc::strong_count(&self.0) > 1
    }
}

impl fmt::Debug for MemoryHold {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("MemoryHold")
    }
}

/// One batch of a result in the memory of the cache. Its `Debug` form shows its size, never its
/// values (ENG-3.10).
#[derive(Clone)]
pub struct GatheredBatch {
    /// The batch, over its Arrow IPC bytes.
    pub batch: RecordBatch,
    /// Its bytes as the executor delivered it, counted as LIM-6.2 states: what the limit of
    /// whoever asks is compared with (CCH-2.4a).
    pub bytes: u64,
    /// Whoever hands the batch on keeps this until it was taken.
    pub hold: MemoryHold,
}

impl fmt::Debug for GatheredBatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "GatheredBatch({} rows)", self.batch.num_rows())
    }
}

/// A complete result. Whoever delivers it holds it until the delivery ends, and it is not evicted
/// meanwhile (CCH-5.3). It has nothing of who computed it (CCH-2.5).
#[derive(Debug, Clone)]
pub struct CachedResult {
    /// What is known of it.
    pub facts: ResultFacts,
    /// Its batches, in order.
    pub batches: Vec<GatheredBatch>,
}
