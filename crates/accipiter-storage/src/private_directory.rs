//! The check that a directory belongs only to Accipiter, with the platform rules of the secrets
//! directory (TEC-1.7, EXD-3.5).
//!
//! A directory is private when it exists, belongs to the user Accipiter runs as, and no other
//! user may read it: on Linux and macOS no bit of its mode for the group or for others, on
//! Windows no access control entry that lets anyone but its owner, `SYSTEM` and
//! `Administrators` read it ([`crate::secrets::is_private`]).

use std::fs;
use std::path::Path;

use accipiter_ports::{DirectoryNotPrivate, PrivateDirectoryCheck};

/// The name of the file created, then removed, to learn which user Accipiter runs as. It starts
/// with `.`, so no other reader takes it for its own.
const OWNER_PROBE: &str = ".accipiter-owner-probe";

/// The check of the platform Accipiter runs on.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlatformDirectoryCheck;

impl PrivateDirectoryCheck for PlatformDirectoryCheck {
    fn create(&self, path: &Path) -> Result<(), DirectoryNotPrivate> {
        match create_private(path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(DirectoryNotPrivate),
        }
        self.check(path)
    }

    fn check(&self, path: &Path) -> Result<(), DirectoryNotPrivate> {
        let metadata = fs::metadata(path).map_err(|_| DirectoryNotPrivate)?;
        if !metadata.is_dir() || !crate::secrets::is_private(path, &metadata) {
            return Err(DirectoryNotPrivate);
        }
        if belongs_to_this_user(path, &metadata) {
            Ok(())
        } else {
            Err(DirectoryNotPrivate)
        }
    }
}

/// Creates the directory at `path` with no permission for the group or for others.
#[cfg(unix)]
fn create_private(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;

    fs::DirBuilder::new().mode(0o700).create(path)
}

/// Creates the directory at `path`, which takes the access control list of its parent.
#[cfg(windows)]
fn create_private(path: &Path) -> std::io::Result<()> {
    fs::create_dir(path)
}

/// Whether the directory at `path` belongs to the user Accipiter runs as: the owner of a file
/// Accipiter creates in it.
#[cfg(unix)]
fn belongs_to_this_user(path: &Path, metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;

    let probe = path.join(OWNER_PROBE);
    let created = fs::write(&probe, []).and_then(|()| fs::metadata(&probe));
    let _ = fs::remove_file(&probe);
    created.is_ok_and(|created| created.uid() == metadata.uid())
}

/// Whether the directory at `path` can be written by the user Accipiter runs as. On Windows the
/// owner is part of the access control list check, which lets only the owner, `SYSTEM` and
/// `Administrators` read; this only confirms that Accipiter can use the directory.
#[cfg(windows)]
fn belongs_to_this_user(path: &Path, _metadata: &fs::Metadata) -> bool {
    let probe = path.join(OWNER_PROBE);
    let created = fs::write(&probe, []);
    let _ = fs::remove_file(&probe);
    created.is_ok()
}
