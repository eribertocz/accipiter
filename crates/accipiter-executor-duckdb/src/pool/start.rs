//! The start of the worker processes of a lane (EXD-1.1, EXD-2.2, EXD-3.5, LIM-2.5).

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Condvar, Mutex};

use accipiter_ports::{Clock, Lane, PrivateDirectoryCheck};

use super::{PoolDeclaration, Slot, WorkerPool, stop_all};
use crate::engine::EXPECTED_ENGINE_VERSION;
use crate::extension_directory::ExtensionRoot;
use crate::failure::ExecutorStartFailure;
use crate::messages::StartOrder;
use crate::preparation::Preparation;
use crate::process::{StartFailure, WorkerProcess};

/// The lane whose processes keep the directory names of a replica of one lane: `worker-<n>`.
const FIRST_LANE: &str = "screen";

impl WorkerPool {
    /// Creates the private temporary directory of each process with `directories` (EXD-3.5)
    /// and starts every process of the lane `screen`; returns once each engine is prepared and of
    /// the expected version (EXD-2.2).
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
        let lane = Lane::new(FIRST_LANE.to_owned());
        let slots = slots(&lane, &declaration, directories, &ExtensionRoot::default())?;
        Self::started(lane, declaration, slots, clock, expected_engine_version)
    }

    /// [`WorkerPool::start`] for `lane`, one of those of a replica, which share `extensions`.
    ///
    /// # Errors
    ///
    /// As [`WorkerPool::start`].
    pub fn start_in(
        lane: Lane,
        declaration: PoolDeclaration,
        directories: &dyn PrivateDirectoryCheck,
        extensions: &ExtensionRoot,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, ExecutorStartFailure> {
        let slots = slots(&lane, &declaration, directories, extensions)?;
        Self::started(lane, declaration, slots, clock, EXPECTED_ENGINE_VERSION)
    }

    /// The pool of `lane` with `slots`, once the process of each started.
    fn started(
        lane: Lane,
        declaration: PoolDeclaration,
        mut slots: Vec<Slot>,
        clock: Arc<dyn Clock>,
        expected_engine_version: &str,
    ) -> Result<Self, ExecutorStartFailure> {
        let pool = Self {
            lane,
            program: declaration.program,
            expected_engine_version: expected_engine_version.to_owned(),
            recycling: declaration.recycling,
            cancel_grace: declaration.cancel_grace,
            clock,
            slots: Mutex::new(Vec::new()),
            freed: Condvar::new(),
            stopping: AtomicBool::new(false),
            alive: Mutex::default(),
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
        pool.count_alive(&mut slots);
        *pool.lock() = slots;
        Ok(pool)
    }
}

/// The slots of the processes of `lane`, none started, each with its private directory.
fn slots(
    lane: &Lane,
    declaration: &PoolDeclaration,
    directories: &dyn PrivateDirectoryCheck,
    extensions: &ExtensionRoot,
) -> Result<Vec<Slot>, ExecutorStartFailure> {
    let extension_root = extensions.prepared(&declaration.temporary_root, directories)?;
    let numbers = 0..declaration.workers.get();
    let slots = numbers.map(|number| {
        let directory = declaration
            .temporary_root
            .join(directory_name(lane, number));
        directories
            .create(&directory)
            .map_err(|_| ExecutorStartFailure::TemporaryDirectoryNotPrivate)?;
        Ok(Slot {
            preparation: Preparation::new(
                declaration.resources,
                directory,
                extension_root.clone(),
                declaration.source_locations.clone(),
            ),
            process: None,
            busy: false,
            publication: None,
        })
    });
    slots.collect()
}

/// The name of the temporary directory of the process `number` of `lane`: that of a replica of
/// one lane for `screen`, and one of its own for any other.
fn directory_name(lane: &Lane, number: usize) -> String {
    match lane.as_str() {
        FIRST_LANE => format!("worker-{number}"),
        other => format!("worker-{other}-{number}"),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lim_2_5_the_processes_of_each_lane_have_their_own_directories() {
        let name = |lane: &str| directory_name(&Lane::new(lane.to_owned()), 1);
        assert_eq!(name("screen"), "worker-1");
        assert_eq!(name("external"), "worker-external-1");
    }
}
