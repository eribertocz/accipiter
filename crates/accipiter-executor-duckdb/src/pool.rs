//! The worker processes of one lane: each serves one query at a time (EXD-1.2), a lost one is
//! replaced and raises an alarm (EXD-1.5), and one past its queries or its lifetime is replaced
//! when it becomes free (EXD-1.7).
//!
//! A process is prepared for one publication at a time (EXD-4.8): it may read exactly the
//! locations of that publication (EXD-3.2). A request is given a free process already prepared
//! for its publication when there is one (LIM-5.5); otherwise a free process prepared for the
//! same locations, which detaches and attaches again; otherwise a free process, replaced by one
//! prepared for the locations of the publication.

mod deferred;
mod start;
mod stop;

use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use accipiter_contracts::telemetry::METRIC_TARGET;
use accipiter_ports::{Clock, Lane, PortFuture, ReadinessProbe};
use std::time::Duration;

use arrow::array::RecordBatch;

use crate::failure::{ExecutionError, SourcedFailure};
use crate::messages::{QueryFailure, StartOrder};
use crate::meter::Meter;
use crate::preparation::{LaneResources, Preparation};
use crate::process::{Grace, RunFailure, WorkerProcess};
use crate::request::{ExecutionRequest, conformed, prepare};
use crate::settings::Recycling;
pub(crate) use deferred::DeferredPool;

/// The alarm type of a lost worker process (EXD-1.5, OPS-5.7).
const WORKER_LOST_ALARM: &str = "worker_lost";

/// What a pool of worker processes is made of.
#[derive(Debug, Clone)]
pub struct PoolDeclaration {
    /// The `accipiter-worker` binary.
    pub program: PathBuf,
    /// The number of processes of the lane (`workers`).
    pub workers: NonZeroUsize,
    /// The resources of each process (EXD-3.1).
    pub resources: LaneResources,
    /// The directory under which each process gets its own temporary directory:
    /// `storage.local_temp` (EXD-3.1, EXD-3.5).
    pub temporary_root: PathBuf,
    /// The locations of the sources the processes may read (EXD-3.2).
    pub source_locations: Vec<String>,
    /// When a process is replaced (EXD-1.7).
    pub recycling: Recycling,
    /// How long a process has to confirm an interruption: `cancel_grace_seconds` (EXD-6.3).
    pub cancel_grace: Duration,
}

/// One slot of the pool: its preparation, its process, absent while it runs a query or after a
/// replacement failed, and the publication it last read (EXD-4.8).
#[derive(Debug)]
struct Slot {
    preparation: Preparation,
    process: Option<WorkerProcess>,
    busy: bool,
    publication: Option<String>,
}

/// A slot taken for one request: its index, its process, and whether the process must be
/// replaced by one prepared for the publication of the request first (EXD-4.8).
struct Taken {
    index: usize,
    process: Option<WorkerProcess>,
    prepare: bool,
}

/// The worker processes of one lane.
pub struct WorkerPool {
    lane: Lane,
    program: PathBuf,
    expected_engine_version: String,
    recycling: Recycling,
    cancel_grace: Duration,
    clock: Arc<dyn Clock>,
    slots: Mutex<Vec<Slot>>,
    freed: Condvar,
    stopping: AtomicBool,
}

impl std::fmt::Debug for WorkerPool {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WorkerPool")
            .field("lane", &self.lane)
            .field("program", &self.program)
            .finish_non_exhaustive()
    }
}

impl WorkerPool {
    fn lock(&self) -> MutexGuard<'_, Vec<Slot>> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Executes `request` in a free process, waiting for one, and hands each batch of its
    /// result to `deliver` as it arrives, with the types of the plan (EXD-5.4, EXD-5.5).
    ///
    /// The main process counts the rows and the time and interrupts the query over its limits
    /// (EXD-6.1, EXD-6.2) or when it is cancelled (EXD-6.3). A process that does not confirm an
    /// interruption within the grace period, that is lost, or whose engine is no longer healthy
    /// after an exhaustion of resources, is terminated and replaced (EXD-1.5, EXD-6.3, EXD-6.4);
    /// a lost one raises the alarm `worker_lost` and its query is not retried. A process past
    /// its queries or its lifetime is replaced once free (EXD-1.7).
    ///
    /// # Errors
    ///
    /// [`ExecutionError`]: the batches already delivered are then not a result (PRI-1).
    pub fn execute(
        &self,
        request: &ExecutionRequest<'_>,
        deliver: &mut dyn FnMut(RecordBatch),
    ) -> Result<(), ExecutionError> {
        self.execute_sourced(request, deliver)
            .map_err(|failure| failure.error)
    }

    /// [`WorkerPool::execute`], whose failure names the source that cannot be read (LIM-9.1a).
    pub(crate) fn execute_sourced(
        &self,
        request: &ExecutionRequest<'_>,
        deliver: &mut dyn FnMut(RecordBatch),
    ) -> Result<(), SourcedFailure> {
        let (query, schema) = prepare(request, self.clock.as_ref())?;
        let publication = &request.publication.id;
        let Taken {
            index,
            process,
            prepare,
        } = self.take(publication, &request.publication.readable_locations());
        let process = match process {
            Some(stale) if prepare => {
                stale.stop();
                None
            }
            kept => kept,
        };
        // A slot whose replacement did not start gets a new process before its next query.
        let Some(mut process) = process.or_else(|| self.launch(index)) else {
            self.give_back(index, None, None);
            return Err(ExecutionError::WorkerLost.into());
        };
        let mut meter = Meter::start(self.clock.as_ref(), request.limits, request.cancellation);
        let mut typed = |batch: RecordBatch| conformed(&batch, &schema).map(&mut *deliver);
        let grace = Grace {
            period: self.cancel_grace,
            stopping: &self.stopping,
        };
        let outcome = process.run(&query, &mut meter, grace, &mut typed);
        let kept = self.after(index, process, &outcome);
        self.give_back(index, kept, Some(publication));
        outcome.map_err(|failure| match failure {
            RunFailure::Lost => ExecutionError::WorkerLost.into(),
            RunFailure::Query(failure) => SourcedFailure::from(failure),
            RunFailure::Stopped(stop) | RunFailure::Unconfirmed(stop) => stop.into(),
        })
    }

    /// The process of the slot `index` after a query with `outcome`: kept, or replaced.
    fn after(
        &self,
        index: usize,
        process: WorkerProcess,
        outcome: &Result<(), RunFailure>,
    ) -> Option<WorkerProcess> {
        match outcome {
            Err(RunFailure::Lost) => {
                process.kill();
                record_alarm();
                self.launch(index)
            }
            Err(
                RunFailure::Unconfirmed(_)
                | RunFailure::Query(QueryFailure::ResourcesExceeded { healthy: false }),
            ) => {
                process.kill();
                self.launch(index)
            }
            _ if self
                .recycling
                .is_due(process.queries(), process.lifetime(&self.clock)) =>
            {
                process.stop();
                self.launch(index)
            }
            _ => Some(process),
        }
    }

    /// Takes a free slot for the publication `publication`, whose locations are `locations`,
    /// waiting until one is free (LIM-5.5, EXD-4.8).
    fn take(&self, publication: &str, locations: &BTreeSet<String>) -> Taken {
        loop {
            let mut slots = self
                .freed
                .wait_while(self.lock(), |slots| slots.iter().all(|slot| slot.busy))
                .unwrap_or_else(PoisonError::into_inner);
            let free = slots.iter().enumerate().filter(|(_, slot)| !slot.busy);
            let candidates: Vec<Candidate<'_>> = free
                .map(|(index, slot)| Candidate {
                    index,
                    reads: slot.preparation.is_prepared_for(locations),
                    prepared_for: slot.publication.as_deref(),
                })
                .collect();
            let chosen = choose(&candidates, publication);
            drop(candidates);
            if let Some((index, prepare)) = chosen
                && let Some(slot) = slots.get_mut(index)
            {
                if prepare {
                    slot.preparation = slot.preparation.reading(locations);
                }
                slot.busy = true;
                return Taken {
                    index,
                    process: slot.process.take(),
                    prepare,
                };
            }
        }
    }

    /// Frees the slot `index` with `process`, which last read `publication` if it read one.
    fn give_back(&self, index: usize, process: Option<WorkerProcess>, publication: Option<&str>) {
        let mut slots = self.lock();
        if let Some(slot) = slots.get_mut(index) {
            slot.process = process;
            slot.busy = false;
            slot.publication = publication.map(str::to_owned);
        }
        drop(slots);
        self.freed.notify_all();
    }

    /// Starts a new process for the slot `index`, or `None` when it does not start or the pool
    /// stops.
    fn launch(&self, index: usize) -> Option<WorkerProcess> {
        if self.stopping.load(Ordering::Acquire) {
            return None;
        }
        let preparation = self.lock().get(index)?.preparation.clone();
        let order = StartOrder {
            expected_engine_version: self.expected_engine_version.clone(),
            preparation,
        };
        WorkerProcess::start(&self.program, order, &self.clock).ok()
    }

    /// Whether at least one worker process is ready: one running a query, or a free one that
    /// has not exited (API-9.2).
    #[must_use]
    pub fn has_ready_worker(&self) -> bool {
        self.lock()
            .iter_mut()
            .any(|slot| slot.busy || slot.process.as_mut().is_some_and(WorkerProcess::is_running))
    }

    /// The identifiers of the processes that are free now, for the tests of EXD-1.
    #[must_use]
    pub fn process_ids(&self) -> Vec<u32> {
        self.lock()
            .iter()
            .filter_map(|slot| slot.process.as_ref().map(WorkerProcess::process_id))
            .collect()
    }
}

/// A free slot, as the choice of a process for one request sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Candidate<'a> {
    index: usize,
    /// Whether its process may read exactly the locations of the publication of the request.
    reads: bool,
    /// The publication it last read.
    prepared_for: Option<&'a str>,
}

/// The free slot a request of `publication` takes among `candidates`, and whether its process
/// must first be prepared again for the locations of that publication: one already prepared for
/// it, else one prepared for the same locations, else the first free one (LIM-5.5, EXD-4.8).
fn choose(candidates: &[Candidate<'_>], publication: &str) -> Option<(usize, bool)> {
    let prepared = candidates
        .iter()
        .find(|candidate| candidate.reads && candidate.prepared_for == Some(publication));
    let readable = || candidates.iter().find(|candidate| candidate.reads);
    prepared
        .or_else(readable)
        .or_else(|| candidates.first())
        .map(|candidate| (candidate.index, !candidate.reads))
}

/// The worker processes as a dependency of `/readyz`, asked in the background (API-9.2).
impl ReadinessProbe for WorkerPool {
    fn is_available(&self) -> PortFuture<'_, bool> {
        let ready = self.has_ready_worker();
        Box::pin(async move { ready })
    }
}

fn stop_all(slots: Vec<Slot>) {
    for process in slots.into_iter().filter_map(|slot| slot.process) {
        process.stop();
    }
}

/// Records the alarm of a lost process as the metric `accipiter_alarms_total` (OPS-5.7).
fn record_alarm() {
    tracing::info!(
        target: METRIC_TARGET,
        metric = "accipiter_alarms_total",
        "type" = WORKER_LOST_ALARM,
        value = 1_u64
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(index: usize, reads: bool, prepared_for: Option<&str>) -> Candidate<'_> {
        Candidate {
            index,
            reads,
            prepared_for,
        }
    }

    #[test]
    fn lim_5_5_a_free_process_prepared_for_the_publication_is_preferred() {
        let free = [
            candidate(0, true, Some("other")),
            candidate(1, true, Some("pinned")),
            candidate(2, false, None),
        ];
        assert_eq!(choose(&free, "pinned"), Some((1, false)));
    }

    #[test]
    fn exd_4_8_else_a_process_that_reads_its_locations_attaches_it_again() {
        let free = [
            candidate(0, false, Some("pinned")),
            candidate(1, true, Some("other")),
        ];
        assert_eq!(choose(&free, "pinned"), Some((1, false)));
    }

    #[test]
    fn exd_4_8_else_the_first_free_process_is_prepared_for_its_locations() {
        let free = [
            candidate(3, false, Some("other")),
            candidate(4, false, None),
        ];
        assert_eq!(choose(&free, "pinned"), Some((3, true)));
        assert_eq!(choose(&[], "pinned"), None);
    }
}
