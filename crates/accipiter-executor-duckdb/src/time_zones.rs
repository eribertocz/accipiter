//! The time-zone names of the engine, read in a worker process of their own (SES-3.3,
//! EXD-2.5): the column `name` of `pg_timezone_names()`, the time-zone data of the pinned
//! `DuckDB` build through its `icu` extension.
//!
//! The process is prepared like any worker process (EXD-2.2, EXD-3), with no source to read,
//! receives one fixed request that carries no SQL, answers the names, and is stopped. No SQL
//! leaves the executor (ENG-1).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use accipiter_ports::{Clock, PrivateDirectoryCheck};

use crate::engine::EXPECTED_ENGINE_VERSION;
use crate::extension_directory;
use crate::failure::ExecutorStartFailure;
use crate::messages::StartOrder;
use crate::preparation::{LaneResources, Preparation};
use crate::process::{RunFailure, WorkerProcess};

/// The temporary directory of the process, under `storage.local_temp` (EXD-3.5).
const TEMPORARY_DIRECTORY: &str = "time-zones";

/// How the time-zone names are read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeZoneReading {
    /// The `accipiter-worker` binary.
    pub program: PathBuf,
    /// The resources of the process, those of the lane (EXD-3.1).
    pub resources: LaneResources,
    /// `storage.local_temp`, under which the process gets its own temporary directory and its
    /// extension directory (EXD-3.5, EXD-3.5a).
    pub temporary_root: PathBuf,
    /// How long the process has to answer, the timeout of the lane.
    pub timeout: Duration,
}

/// Why the time-zone names could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeZoneReadFailure {
    /// The worker process did not start.
    Start(ExecutorStartFailure),
    /// The process ended, its channel broke, or it did not answer in time.
    Lost,
    /// The engine could not read the names.
    Engine,
}

/// Reads the time-zone names of the engine in a worker process of `reading`, whose private
/// directories are created with `directories`; the names are compared byte for byte by whoever
/// holds them (SES-3.3).
///
/// # Errors
///
/// [`TimeZoneReadFailure`].
pub fn read_time_zone_names(
    reading: &TimeZoneReading,
    directories: &dyn PrivateDirectoryCheck,
    clock: &Arc<dyn Clock>,
) -> Result<BTreeSet<String>, TimeZoneReadFailure> {
    read_time_zone_names_expecting(reading, directories, clock, EXPECTED_ENGINE_VERSION)
}

/// [`read_time_zone_names`], expecting the engine version `expected_engine_version` (EXD-2.2,
/// EXD-2.5).
///
/// # Errors
///
/// As [`read_time_zone_names`].
pub fn read_time_zone_names_expecting(
    reading: &TimeZoneReading,
    directories: &dyn PrivateDirectoryCheck,
    clock: &Arc<dyn Clock>,
    expected_engine_version: &str,
) -> Result<BTreeSet<String>, TimeZoneReadFailure> {
    let not_private =
        TimeZoneReadFailure::Start(ExecutorStartFailure::TemporaryDirectoryNotPrivate);
    let extension_root = reading.temporary_root.join(extension_directory::EXTENSIONS);
    directories
        .create(&extension_root)
        .map_err(|_| not_private)?;
    let temporary_directory = reading.temporary_root.join(TEMPORARY_DIRECTORY);
    directories
        .create(&temporary_directory)
        .map_err(|_| not_private)?;
    let order = StartOrder {
        expected_engine_version: expected_engine_version.to_owned(),
        preparation: Preparation::new(
            reading.resources,
            temporary_directory,
            extension_root,
            Vec::new(),
        ),
    };
    let mut process = WorkerProcess::start(&reading.program, order, clock)
        .map_err(|failure| TimeZoneReadFailure::Start(ExecutorStartFailure::from(failure)))?;
    match process.time_zone_names(reading.timeout, clock.as_ref()) {
        Ok(names) => {
            process.stop();
            Ok(names.into_iter().collect())
        }
        Err(failure) => {
            process.kill();
            Err(match failure {
                RunFailure::Query(_) => TimeZoneReadFailure::Engine,
                RunFailure::Lost | RunFailure::Stopped(_) | RunFailure::Unconfirmed(_) => {
                    TimeZoneReadFailure::Lost
                }
            })
        }
    }
}
