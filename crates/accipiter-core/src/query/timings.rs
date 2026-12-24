//! The time of each stage of a data request, which its end record carries (AUD-3.1, decision
//! 0087).
//!
//! A stage is timed from its start to its end by the monotonic clock of the core (ENG-4.2), in
//! whole milliseconds, truncated. A stage that started and failed is timed too; a stage that did
//! not start has no entry: stage 6 without a cache or with a plan that is not looked up (REC-7.2),
//! and stage 7 of a result of the cache.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use accipiter_ports::{Clock, MonotonicInstant};

/// A stage of REC-4 from 1 to 8, under the key of its entry in `timings_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stage {
    /// Stage 1: the request is read and checked.
    Receive,
    /// Stage 2: the caller is identified and its scopes are checked.
    Identify,
    /// Stage 3: the limits.
    Limit,
    /// Stage 4: the model and the publication are pinned.
    Pin,
    /// Stage 5: the question is compiled.
    Compile,
    /// Stage 6: the cache is looked up.
    Cache,
    /// Stage 7: the plan is executed, by this request or by the one whose execution it shares.
    Execute,
    /// Stage 8: the receipt is signed.
    Receipt,
}

impl Stage {
    /// The key of the stage in `timings_ms`.
    const fn key(self) -> &'static str {
        match self {
            Self::Receive => "receive",
            Self::Identify => "identify",
            Self::Limit => "limit",
            Self::Pin => "pin",
            Self::Compile => "compile",
            Self::Cache => "cache",
            Self::Execute => "execute",
            Self::Receipt => "receipt",
        }
    }
}

/// The time of the stages of one request that started, shared by every part of the core that
/// runs one of them.
#[derive(Debug, Clone, Default)]
pub(crate) struct StageTimings(Arc<Mutex<BTreeMap<&'static str, Duration>>>);

impl StageTimings {
    /// Starts timing `stage` by `clock`; it ends when the returned timer is dropped.
    pub(crate) fn start(&self, stage: Stage, clock: &Arc<dyn Clock>) -> StageTimer {
        StageTimer {
            timings: self.clone(),
            stage,
            clock: Arc::clone(clock),
            started: clock.now_monotonic(),
        }
    }

    /// The whole milliseconds of each stage that started, by its key.
    pub(crate) fn milliseconds(&self) -> BTreeMap<String, u64> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(key, elapsed)| {
                let milliseconds = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
                ((*key).to_owned(), milliseconds)
            })
            .collect()
    }

    /// Adds `elapsed` to `stage`: a stage the core runs in two parts, such as stage 2 and its
    /// scopes, counts both before it is truncated.
    fn add(&self, stage: Stage, elapsed: Duration) {
        let mut timings = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = timings.entry(stage.key()).or_insert(Duration::ZERO);
        *entry = entry.saturating_add(elapsed);
    }
}

/// A stage being timed: its time is kept when it is dropped, whether the stage succeeded or
/// failed.
pub(crate) struct StageTimer {
    timings: StageTimings,
    stage: Stage,
    clock: Arc<dyn Clock>,
    started: MonotonicInstant,
}

impl Drop for StageTimer {
    fn drop(&mut self) {
        let elapsed = self.clock.now_monotonic().duration_since(self.started);
        self.timings.add(self.stage, elapsed);
    }
}
