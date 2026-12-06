//! The check that a directory belongs only to Accipiter (TEC-1.7, EXD-3.5).
//!
//! What makes a directory private depends on the platform: permissions on Linux and macOS,
//! access control lists on Windows. The storage component holds that code (TEC-1.7); the
//! components that need a private directory, such as the temporary directories of the `DuckDB`
//! worker processes, receive it through this interface.

use std::fmt;
use std::path::Path;

/// Creates and checks directories that belong only to the user Accipiter runs as and that no
/// other user may read.
pub trait PrivateDirectoryCheck: Send + Sync {
    /// Creates the directory at `path` if it does not exist, readable only by the user
    /// Accipiter runs as, then checks it as [`PrivateDirectoryCheck::check`] does. Its parent
    /// must exist.
    ///
    /// # Errors
    ///
    /// [`DirectoryNotPrivate`] when it cannot be created or is not private.
    fn create(&self, path: &Path) -> Result<(), DirectoryNotPrivate>;

    /// Checks the directory at `path`, after following symbolic links.
    ///
    /// # Errors
    ///
    /// [`DirectoryNotPrivate`] when `path` is not a directory, cannot be checked, belongs to
    /// another user or may be read by another user.
    fn check(&self, path: &Path) -> Result<(), DirectoryNotPrivate>;
}

/// A directory that is missing, cannot be checked or is not private. It carries no path and no
/// message of the system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirectoryNotPrivate;

impl fmt::Display for DirectoryNotPrivate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the directory is not private")
    }
}

impl std::error::Error for DirectoryNotPrivate {}
