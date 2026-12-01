//! The permission check of the secrets directory: the only platform-dependent code of the
//! secrets (TEC-1.7).
//!
//! On Linux and macOS a path is readable by another user when its mode has any bit for the group
//! or for others (`mode & 0o077`, OPS-4.1). On Windows the check of the access control list is
//! not built yet: it waits for the decision of issue #95, and this module accepts every path
//! there.

use std::fs::Metadata;
use std::path::Path;

use super::SecretError;

/// Checks the directory at `path` and every entry in it (OPS-4.1).
///
/// Each entry is checked after following symbolic links; a subdirectory is checked on its own
/// mode and its content is not read. A path that cannot be checked is refused.
pub(super) fn check_directory(path: &Path) -> Result<(), SecretError> {
    check_entry(path)?;
    let entries = std::fs::read_dir(path).map_err(|_| SecretError::permissions(path))?;
    for entry in entries {
        let entry = entry.map_err(|_| SecretError::permissions(path))?;
        check_entry(&entry.path())?;
    }
    Ok(())
}

/// Checks one path, after following symbolic links.
pub(super) fn check_entry(path: &Path) -> Result<(), SecretError> {
    let metadata = std::fs::metadata(path).map_err(|_| SecretError::permissions(path))?;
    if is_private(&metadata) {
        Ok(())
    } else {
        Err(SecretError::permissions(path))
    }
}

/// Whether no other user may read the path of `metadata`: no bit for the group or for others.
#[cfg(unix)]
pub(super) fn is_private(metadata: &Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;

    const GROUP_AND_OTHERS: u32 = 0o077;
    metadata.permissions().mode() & GROUP_AND_OTHERS == 0
}

/// Whether no other user may read the path of `metadata`. The check of the access control list
/// waits for issue #95 (TEC-1.7), so every path is accepted on this platform.
#[cfg(not(unix))]
pub(super) fn is_private(_metadata: &Metadata) -> bool {
    true
}
