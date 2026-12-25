//! The extension directories of EXD-3.5a: `<storage.local_temp>/extensions/<process id>/`,
//! one per process that runs the engine, holding only the extension files of EXD-2.4.
//!
//! A process keeps its extension files open with a shared lock for as long as it lives (see
//! [`hold`]); the lock goes with the process. The `ducklake` file, written first, marks the
//! directory as held. A directory whose `ducklake` file no process holds belongs
//! to a process that no longer runs, and [`sweep`] removes it; a held one belongs to a live
//! process, of this replica or of another that shares the same `storage.local_temp`, and is
//! left.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use accipiter_ports::PrivateDirectoryCheck;

use crate::embedded::DUCKLAKE;
use crate::failure::ExecutorStartFailure;

/// The name of the directory, under `storage.local_temp`, that holds the extension directories.
pub const EXTENSIONS: &str = "extensions";

/// The extension directory of the process `process_id` under `root`, the directory
/// `<storage.local_temp>/extensions`.
#[must_use]
pub fn of_process(root: &Path, process_id: u32) -> PathBuf {
    root.join(process_id.to_string())
}

/// Opens the extension file at `path` and takes a shared lock on it, which lasts as long as
/// the returned file stays open or the process lives.
///
/// # Errors
///
/// The error of the system when the file cannot be opened or locked.
pub fn hold(path: &Path) -> io::Result<File> {
    let file = File::open(path)?;
    file.lock_shared()?;
    Ok(file)
}

/// The directory that holds the extension directories of every lane of a replica, prepared once:
/// lanes whose processes start at the same time never sweep what another is writing.
#[derive(Debug, Default)]
pub struct ExtensionRoot(Mutex<Option<PathBuf>>);

impl ExtensionRoot {
    /// The directory, prepared under `temporary_root` the first time (see [`prepare_root`]).
    ///
    /// # Errors
    ///
    /// As [`prepare_root`].
    pub fn prepared(
        &self,
        temporary_root: &Path,
        directories: &dyn PrivateDirectoryCheck,
    ) -> Result<PathBuf, ExecutorStartFailure> {
        let mut prepared = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(root) = prepared.as_ref() {
            return Ok(root.clone());
        }
        let root = prepare_root(temporary_root, directories)?;
        *prepared = Some(root.clone());
        Ok(root)
    }
}

/// Creates the private directory that holds the extension directories,
/// `<temporary_root>/extensions`, and removes those of processes that no longer run, leaving
/// those of live processes, of this replica or another (EXD-3.5a).
///
/// # Errors
///
/// [`ExecutorStartFailure::TemporaryDirectoryNotPrivate`] when it cannot be created, is not
/// private or cannot be swept.
pub fn prepare_root(
    temporary_root: &Path,
    directories: &dyn PrivateDirectoryCheck,
) -> Result<PathBuf, ExecutorStartFailure> {
    let root = temporary_root.join(EXTENSIONS);
    directories
        .create(&root)
        .map_err(|_| ExecutorStartFailure::TemporaryDirectoryNotPrivate)?;
    sweep(&root).map_err(|_| ExecutorStartFailure::TemporaryDirectoryNotPrivate)?;
    Ok(root)
}

/// Removes, under `root`, the extension directories whose file no process holds: those of
/// processes that no longer run. A directory whose file is held, or that has no file yet
/// because its process is still starting, is left.
///
/// # Errors
///
/// The error of the system when `root` cannot be read or a directory cannot be removed.
pub fn sweep(root: &Path) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        let directory = entry?.path();
        if directory.is_dir() && is_abandoned(&DUCKLAKE.path_in(&directory)) {
            fs::remove_dir_all(&directory)?;
        }
    }
    Ok(())
}

/// Whether the extension file at `path` exists and no process holds it.
fn is_abandoned(path: &Path) -> bool {
    let Ok(file) = File::open(path) else {
        return false;
    };
    match file.try_lock() {
        Ok(()) => true,
        Err(TryLockError::WouldBlock | TryLockError::Error(_)) => false,
    }
}

/// Removes the extension directory of a process that has exited. A directory already gone is
/// not an error.
///
/// # Errors
///
/// The error of the system when the directory cannot be removed.
pub fn remove(directory: &Path) -> io::Result<()> {
    match fs::remove_dir_all(directory) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        outcome => outcome,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(test: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "accipiter-extension-directories-{}-{test}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn directory_with_file(root: &Path, process_id: u32) -> PathBuf {
        let directory = of_process(root, process_id);
        fs::create_dir(&directory).unwrap();
        fs::write(DUCKLAKE.path_in(&directory), b"extension").unwrap();
        directory
    }

    #[test]
    fn exd_3_5a_the_directory_of_a_process_is_named_after_its_identifier() {
        assert_eq!(
            of_process(Path::new("extensions"), 4242),
            Path::new("extensions").join("4242")
        );
    }

    #[test]
    fn exd_3_5a_the_sweep_removes_abandoned_directories_and_leaves_held_ones() {
        let root = root("sweep");
        let abandoned = directory_with_file(&root, 1);
        let held_directory = directory_with_file(&root, 2);
        let starting = of_process(&root, 3);
        fs::create_dir(&starting).unwrap();
        let held = hold(&DUCKLAKE.path_in(&held_directory)).unwrap();
        sweep(&root).unwrap();
        assert!(!abandoned.exists());
        assert!(DUCKLAKE.path_in(&held_directory).is_file());
        assert!(starting.is_dir());
        drop(held);
        sweep(&root).unwrap();
        assert!(!held_directory.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn exd_3_5a_removing_a_directory_already_gone_is_not_an_error() {
        let root = root("gone");
        let directory = directory_with_file(&root, 5);
        remove(&directory).unwrap();
        assert!(!directory.exists());
        remove(&directory).unwrap();
        fs::remove_dir_all(&root).unwrap();
    }
}
