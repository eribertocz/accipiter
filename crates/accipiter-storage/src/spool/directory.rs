//! The directory of the spools of a process, `<storage.local_temp>/spool/<process id>/`
//! (LIM-7.2a), as the extension directories of EXD-3.5a.
//!
//! A process holds a shared lock on the file [`LOCK`] of its directory for as long as it lives;
//! the lock goes with the process, however it ends. A directory whose file no process holds
//! belongs to a process that no longer runs, and the next replica that starts removes it. A held
//! one belongs to a live process, of this replica or of another that shares the same
//! `storage.local_temp`, and is left.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use accipiter_ports::PrivateDirectoryCheck;

/// The directory, under `storage.local_temp`, that holds the directory of each process.
const SPOOL: &str = "spool";

/// The file a process keeps locked while it lives.
const LOCK: &str = "held";

/// How many times a directory another process removes at the same time is created again.
const ATTEMPTS: usize = 5;

/// The directory of the spools cannot be prepared: it cannot be created, is not private or cannot
/// be cleaned of what earlier processes left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpoolsUnavailable;

impl fmt::Display for SpoolsUnavailable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the private directory of the spools cannot be prepared")
    }
}

impl std::error::Error for SpoolsUnavailable {}

/// The directory of the spools of this process, held until it is dropped.
pub(super) struct SpoolDirectory {
    path: PathBuf,
    /// The lock that says this process lives.
    lock: Option<File>,
}

impl SpoolDirectory {
    /// The directory of the process `process_id`, under `temporary_root`, once those of processes
    /// that no longer run are removed.
    pub(super) fn prepare(
        temporary_root: &Path,
        process_id: u32,
        directories: &dyn PrivateDirectoryCheck,
    ) -> Result<Self, SpoolsUnavailable> {
        let root = temporary_root.join(SPOOL);
        directories.create(&root).map_err(|_| SpoolsUnavailable)?;
        sweep(&root).map_err(|_| SpoolsUnavailable)?;
        let path = root.join(process_id.to_string());
        for _ in 0..ATTEMPTS {
            let held = directories.create(&path).is_ok().then(|| hold(&path));
            if let Some(Ok(Some(lock))) = held {
                return Ok(Self {
                    path,
                    lock: Some(lock),
                });
            }
        }
        Err(SpoolsUnavailable)
    }

    /// The path of the file `name` of the directory.
    pub(super) fn path_of(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for SpoolDirectory {
    fn drop(&mut self) {
        drop(self.lock.take());
        // What cannot be removed now, the next replica that starts removes.
        let _ = remove_if_abandoned(&self.path);
    }
}

/// Takes the shared lock of the directory at `path`; `None` when another process removed the
/// directory in the meantime.
fn hold(path: &Path) -> io::Result<Option<File>> {
    let path = path.join(LOCK);
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    let file = options.open(&path)?;
    file.lock_shared()?;
    Ok(path.try_exists()?.then_some(file))
}

/// Removes, under `root`, the directories of processes that no longer run. One without its lock
/// file belongs to a process that is starting, and is left.
fn sweep(root: &Path) -> io::Result<()> {
    for entry in fs::read_dir(root)? {
        remove_if_abandoned(&entry?.path())?;
    }
    Ok(())
}

/// Removes the directory at `path` if no process holds it. Its lock file goes last, so a removal
/// cut half way is done again by the next replica that starts.
fn remove_if_abandoned(path: &Path) -> io::Result<()> {
    let lock = path.join(LOCK);
    let Ok(held) = File::open(&lock) else {
        return Ok(());
    };
    if held.try_lock().is_err() {
        return Ok(());
    }
    for entry in fs::read_dir(path)? {
        let file = entry?.path();
        if file != lock {
            gone(fs::remove_file(file))?;
        }
    }
    gone(fs::remove_file(&lock))?;
    match fs::remove_dir(path) {
        // Another process with the same identifier already uses it.
        Err(error) if error.kind() == ErrorKind::DirectoryNotEmpty => Ok(()),
        outcome => gone(outcome),
    }
}

/// What was already gone is removed.
fn gone(outcome: io::Result<()>) -> io::Result<()> {
    match outcome {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        outcome => outcome,
    }
}
