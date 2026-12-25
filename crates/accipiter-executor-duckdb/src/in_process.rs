//! Single-process mode: the engine inside the main process, with the same preparation, the same
//! one query at a time, the same limits and the same failures as a worker process (EXD-1.6).
//! A query that does not stop cannot be terminated here: there is no process to replace.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use accipiter_ports::{Clock, PrivateDirectoryCheck};
use arrow::array::RecordBatch;
use duckdb::InterruptHandle;

use crate::engine::{EXPECTED_ENGINE_VERSION, Engine, ExecutionStop, OpenFailure};
use crate::extension_directory;
use crate::failure::{ExecutionError, ExecutorStartFailure};
use crate::meter::{Meter, POLL_INTERVAL};
use crate::preparation::{LaneResources, Preparation};
use crate::request::{ExecutionRequest, conformed, prepare};
use crate::temporary::empty_directory;

/// The engine of the main process.
pub struct InProcessEngine {
    engine: Mutex<Engine>,
    temporary_directory: PathBuf,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for InProcessEngine {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("InProcessEngine")
            .field("temporary_directory", &self.temporary_directory)
            .finish_non_exhaustive()
    }
}

impl InProcessEngine {
    /// Creates the private temporary directory `in-process` under `temporary_root` with
    /// `directories`, empties it, creates the private directory of the extension directories
    /// and removes those of processes that no longer run, this program's earlier runs included
    /// (EXD-3.5a), and opens and prepares the engine (EXD-2.2, EXD-3).
    ///
    /// # Errors
    ///
    /// [`ExecutorStartFailure`] when the directory is not private or the engine does not start.
    pub fn start(
        resources: LaneResources,
        temporary_root: &Path,
        source_locations: Vec<String>,
        directories: &dyn PrivateDirectoryCheck,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, ExecutorStartFailure> {
        let temporary_directory = temporary_root.join("in-process");
        directories
            .create(&temporary_directory)
            .map_err(|_| ExecutorStartFailure::TemporaryDirectoryNotPrivate)?;
        empty_directory(&temporary_directory)
            .map_err(|_| ExecutorStartFailure::TemporaryDirectoryNotPrivate)?;
        let extension_root = extension_directory::prepare_root(temporary_root, directories)?;
        let preparation = Preparation::new(
            resources,
            temporary_directory.clone(),
            extension_root,
            source_locations,
        );
        let engine =
            Engine::open(&preparation, EXPECTED_ENGINE_VERSION).map_err(
                |failure| match failure {
                    OpenFailure::EngineVersion(_) | OpenFailure::ExtensionHash => {
                        ExecutorStartFailure::EngineVersion
                    }
                    OpenFailure::Preparation => ExecutorStartFailure::Preparation,
                },
            )?;
        Ok(Self {
            engine: Mutex::new(engine),
            temporary_directory,
            clock,
        })
    }

    /// Executes `request`, one at a time, and hands each batch of its result to `deliver` with
    /// the types of the plan. The rows are counted as they arrive; the time and the
    /// cancellation are watched on a thread of their own, which interrupts the engine
    /// (EXD-6.1 to EXD-6.3).
    ///
    /// # Errors
    ///
    /// [`ExecutionError`]: the batches already delivered are then not a result (PRI-1).
    pub fn execute(
        &self,
        request: &ExecutionRequest<'_>,
        deliver: &mut dyn FnMut(RecordBatch),
    ) -> Result<(), ExecutionError> {
        let (query, schema) =
            prepare(request, self.clock.as_ref()).map_err(|failure| failure.error)?;
        let mut engine = self.engine.lock().unwrap_or_else(PoisonError::into_inner);
        let interrupt = engine.interrupt_handle();
        let mut meter = Meter::start(self.clock.as_ref(), request.limits, request.cancellation);
        let finished = AtomicBool::new(false);
        let stopped_by_watch = Mutex::new(None);
        let watch = Meter::start(self.clock.as_ref(), request.limits, request.cancellation);
        let outcome = std::thread::scope(|scope| {
            scope.spawn(|| watch_time(&watch, &finished, &stopped_by_watch, &interrupt));
            let mut typed = |batch: RecordBatch| {
                meter.count(batch.num_rows())?;
                conformed(&batch, &schema).map(&mut *deliver)
            };
            let outcome = engine.execute(&query, &mut typed);
            finished.store(true, Ordering::SeqCst);
            outcome
        });
        let watched = stopped_by_watch
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner);
        match outcome {
            Ok(()) => Ok(()),
            Err(ExecutionStop::Delivery(error)) => Err(error),
            Err(ExecutionStop::Failed(failure)) => {
                Err(watched.unwrap_or_else(|| ExecutionError::from(failure)))
            }
        }
    }
}

/// Watches the time and the cancellation of an execution until it finishes, and interrupts the
/// engine when one of them stops it.
fn watch_time(
    meter: &Meter<'_>,
    finished: &AtomicBool,
    stopped: &Mutex<Option<ExecutionError>>,
    interrupt: &InterruptHandle,
) {
    while !finished.load(Ordering::SeqCst) {
        if let Err(stop) = meter.check() {
            *stopped.lock().unwrap_or_else(PoisonError::into_inner) = Some(stop);
            interrupt.interrupt();
            return;
        }
        std::thread::sleep(POLL_INTERVAL);
    }
}

impl Drop for InProcessEngine {
    fn drop(&mut self) {
        let _ = empty_directory(&self.temporary_directory);
    }
}
