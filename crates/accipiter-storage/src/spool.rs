//! The spools of the streamed deliveries of a replica, on its local disk (LIM-7.2, LIM-7.2a).
//!
//! Each spool is a file of the private directory `<storage.local_temp>/spool/<process id>/`,
//! encrypted under a key of its own that exists only in memory ([`sealing`]), and deleted when
//! its request ends. The directory of a process that no longer runs is deleted by the next
//! replica that starts ([`directory`]). The spools of a replica together never pass
//! `storage.local_temp.max_bytes`.

mod directory;
mod file;
mod sealing;

use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use accipiter_ports::{PrivateDirectoryCheck, Randomness, Spool, Spools, StoreError};

use directory::SpoolDirectory;
pub use directory::SpoolsUnavailable;
use file::SpoolFile;

/// The spools of this process.
pub struct LocalSpools {
    directory: Arc<SpoolDirectory>,
    room: Arc<Room>,
    randomness: Arc<dyn Randomness>,
}

impl LocalSpools {
    /// Prepares the directory of the spools of the process `process_id` under `temporary_root`,
    /// the path of `storage.local_temp`, once the directories of processes that no longer run
    /// are deleted. The spools together take at most `max_bytes`.
    ///
    /// # Errors
    ///
    /// [`SpoolsUnavailable`] when the directory cannot be prepared.
    pub fn prepare(
        temporary_root: &Path,
        process_id: u32,
        max_bytes: u64,
        randomness: Arc<dyn Randomness>,
        directories: &dyn PrivateDirectoryCheck,
    ) -> Result<Self, SpoolsUnavailable> {
        let directory = SpoolDirectory::prepare(temporary_root, process_id, directories)?;
        Ok(Self {
            directory: Arc::new(directory),
            room: Arc::new(Room {
                max_bytes,
                used: AtomicU64::new(0),
            }),
            randomness,
        })
    }
}

impl Spools for LocalSpools {
    fn open(&self) -> Result<Box<dyn Spool>, StoreError> {
        let spool = SpoolFile::create(&self.directory, &self.room, self.randomness.as_ref())?;
        Ok(Box::new(spool))
    }
}

impl fmt::Debug for LocalSpools {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LocalSpools")
            .field("room", &self.room)
            .finish_non_exhaustive()
    }
}

/// The bytes the spools of a replica take together, against `storage.local_temp.max_bytes`.
#[derive(Debug)]
struct Room {
    max_bytes: u64,
    used: AtomicU64,
}

impl Room {
    /// Takes `bytes`, or nothing when they do not fit.
    fn take(&self, bytes: u64) -> Result<(), StoreError> {
        let fits = |used: u64| {
            let used = used.checked_add(bytes)?;
            (used <= self.max_bytes).then_some(used)
        };
        self.used
            .try_update(Ordering::AcqRel, Ordering::Acquire, fits)
            .map(|_| ())
            .map_err(|_| StoreError::Full)
    }

    /// Gives back `bytes` taken before.
    fn give_back(&self, bytes: u64) {
        self.used.fetch_sub(bytes, Ordering::AcqRel);
    }
}
