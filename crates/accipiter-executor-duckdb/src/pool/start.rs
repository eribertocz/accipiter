//! The start of the worker processes (EXD-1.1, EXD-2.2, EXD-3.5).

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Condvar, Mutex};

use accipiter_ports::{Clock, PrivateDirectoryCheck};

use super::{PoolDeclaration, Slot, WorkerPool, stop_all};
use crate::engine::EXPECTED_ENGINE_VERSION;
use crate::extension_directory;
use crate::failure::ExecutorStartFailure;
use crate::messages::StartOrder;
use crate::preparation::Preparation;
use crate::process::{StartFailure, WorkerProcess};

impl WorkerPool {
    /// Creates the private temporary directory of each process with `directories` (EXD-3.5)
    /// and starts every process; returns once each engine is prepared and of the expected
    /// version (EXD-2.2).
    ///
    /// # Errors
    ///
    /// [`ExecutorStartFailure`] when a directory is not private or a process does not start.
    pub fn start(
        declaration: PoolDeclaration,
        directories: &dyn PrivateDirectoryCheck,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, ExecutorStartFailure> {
        Self::start_expecting(declaration, directories, clock, EXPECTED_ENGINE_VERSION)
    }

    /// [`WorkerPool::start`], expecting the engine version `expected_engine_version`.
    ///
    /// # Errors
    ///
    /// As [`WorkerPool::start`].
    pub fn start_expecting(
        declaration: PoolDeclaration,
        directories: &dyn PrivateDirectoryCheck,
        clock: Arc<dyn Clock>,
        expected_engine_version: &str,
    ) -> Result<Self, ExecutorStartFailure> {
        let extension_root =
            extension_directory::prepare_root(&declaration.temporary_root, directories)?;
        let mut slots = Vec::with_capacity(declaration.workers.get());
        for number in 0..declaration.workers.get() {
            let directory = declaration.temporary_root.join(format!("worker-{number}"));
            directories
                .create(&directory)
                .map_err(|_| ExecutorStartFailure::TemporaryDirectoryNotPrivate)?;
            slots.push(Slot {
                preparation: Preparation::new(
                    declaration.resources,
                    directory,
                    extension_root.clone(),
                    declaration.source_locations.clone(),
                ),
                process: None,
                busy: false,
                publication: None,
            });
        }
        let pool = Self {
            program: declaration.program,
            expected_engine_version: expected_engine_version.to_owned(),
            recycling: declaration.recycling,
            cancel_grace: declaration.cancel_grace,
            clock,
            slots: Mutex::new(Vec::new()),
            freed: Condvar::new(),
            stopping: AtomicBool::new(false),
        };
        for slot in &mut slots {
            let order = StartOrder {
                expected_engine_version: pool.expected_engine_version.clone(),
                preparation: slot.preparation.clone(),
            };
            match WorkerProcess::start(&pool.program, order, &pool.clock) {
                Ok(process) => slot.process = Some(process),
                Err(failure) => {
                    stop_all(slots);
                    return Err(ExecutorStartFailure::from(failure));
                }
            }
        }
        *pool.lock() = slots;
        Ok(pool)
    }
}

impl From<StartFailure> for ExecutorStartFailure {
    fn from(failure: StartFailure) -> Self {
        match failure {
            StartFailure::Refused(crate::messages::StartRefusal::EngineVersion) => {
                Self::EngineVersion
            }
            StartFailure::Refused(crate::messages::StartRefusal::Preparation) => Self::Preparation,
            StartFailure::Launch => Self::Launch,
        }
    }
}
