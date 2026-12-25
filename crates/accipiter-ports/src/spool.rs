//! The spool of a streamed delivery (LIM-7.1): where the batches a client does not take in time
//! wait, out of the memory of the main process.

use crate::StoreError;

/// The place where the spools of a replica are opened (LIM-7.2a).
///
/// Its functions wait for the disk: the core calls them outside its asynchronous tasks.
pub trait Spools: Send + Sync {
    /// Opens an empty spool, with a key of its own that exists only in memory.
    ///
    /// # Errors
    ///
    /// [`StoreError::Full`] when there is no room for it and [`StoreError::Unavailable`] when it
    /// cannot be written for another reason.
    fn open(&self) -> Result<Box<dyn Spool>, StoreError>;
}

/// What one request keeps on disk, encrypted: parts, read in the order they were written.
///
/// Dropping it deletes it, however the request ends (LIM-7.2).
pub trait Spool: Send + Sync {
    /// Adds `part` after the ones already written.
    ///
    /// # Errors
    ///
    /// As [`Spools::open`]. A spool that failed is of no more use.
    fn write(&mut self, part: Vec<u8>) -> Result<(), StoreError>;

    /// The first part not read yet; `None` when every part written was read.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when it cannot be read, or is not what was written.
    fn read(&mut self) -> Result<Option<Vec<u8>>, StoreError>;
}
