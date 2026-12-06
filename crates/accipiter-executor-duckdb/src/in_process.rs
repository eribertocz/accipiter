//! Single-process mode: the engine inside the main process, with the same preparation, the same
//! one query at a time and the same failures as a worker process (EXD-1.6).

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use accipiter_ports::PrivateDirectoryCheck;
use arrow::array::RecordBatch;

use crate::engine::{EXPECTED_ENGINE_VERSION, Engine, ExecutionStop, OpenFailure};
use crate::failure::{ExecutionError, ExecutorStartFailure};
use crate::messages::WorkerQuery;
use crate::preparation::{LaneResources, Preparation};
use crate::temporary::empty_directory;

/// The engine of the main process.
#[derive(Debug)]
pub struct InProcessEngine {
    engine: Mutex<Engine>,
    temporary_directory: PathBuf,
}

impl InProcessEngine {
    /// Creates the private temporary directory `in-process` under `temporary_root` with
    /// `directories`, empties it, and opens and prepares the engine (EXD-2.2, EXD-3).
    ///
    /// # Errors
    ///
    /// [`ExecutorStartFailure`] when the directory is not private or the engine does not start.
    pub fn start(
        resources: LaneResources,
        temporary_root: &Path,
        source_locations: Vec<String>,
        directories: &dyn PrivateDirectoryCheck,
    ) -> Result<Self, ExecutorStartFailure> {
        let temporary_directory = temporary_root.join("in-process");
        directories
            .create(&temporary_directory)
            .map_err(|_| ExecutorStartFailure::TemporaryDirectoryNotPrivate)?;
        empty_directory(&temporary_directory)
            .map_err(|_| ExecutorStartFailure::TemporaryDirectoryNotPrivate)?;
        let preparation =
            Preparation::new(resources, temporary_directory.clone(), source_locations);
        let engine =
            Engine::open(&preparation, EXPECTED_ENGINE_VERSION).map_err(
                |failure| match failure {
                    OpenFailure::EngineVersion(_) => ExecutorStartFailure::EngineVersion,
                    OpenFailure::Preparation => ExecutorStartFailure::Preparation,
                },
            )?;
        Ok(Self {
            engine: Mutex::new(engine),
            temporary_directory,
        })
    }

    /// Executes `query`, one at a time, and returns its whole result.
    ///
    /// # Errors
    ///
    /// [`ExecutionError`] when the query fails.
    pub fn execute(&self, query: &WorkerQuery) -> Result<Vec<RecordBatch>, ExecutionError> {
        if !query.parameters.is_empty() {
            return Err(ExecutionError::ParametersNotYetBound);
        }
        let engine = self.engine.lock().unwrap_or_else(PoisonError::into_inner);
        let mut batches = Vec::new();
        let mut deliver = |batch| {
            batches.push(batch);
            Ok::<(), ()>(())
        };
        match engine.execute(&query.sql, &mut deliver) {
            Ok(()) => Ok(batches),
            Err(ExecutionStop::Failed(failure)) => Err(ExecutionError::from(failure)),
            Err(ExecutionStop::Delivery(())) => Err(ExecutionError::Engine),
        }
    }
}

impl Drop for InProcessEngine {
    fn drop(&mut self) {
        let _ = empty_directory(&self.temporary_directory);
    }
}
