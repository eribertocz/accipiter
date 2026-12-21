//! The protection of the seal files of a local seals place by the operating system (OPS-2.11).
//!
//! After a file of the seals place is flushed and named, it is made read-only for every user
//! (`std`). On Windows, an access-control entry denying everyone writing and deleting it is
//! added through `accipiter-windows-acl`; on macOS the user-immutable flag is set with
//! `chflags uchg`; on Linux the immutable attribute is set with `chattr +i`, which succeeds only
//! when the process holds the capability to do so. The two commands are the system's own, run
//! without a shell. A protection that cannot be obtained is not an error: what each file
//! obtained is kept, for the status to report (ADM-6.1). These stop a mistake or another
//! program, not the owner of the computer.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

/// What the operating system protects one seal file with (OPS-2.11).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SealProtection {
    /// The file is read-only for every user.
    pub read_only: bool,
    /// Windows: an access-control entry denies everyone writing and deleting it.
    pub deny_entry: bool,
    /// macOS: the user-immutable flag; Linux: the immutable attribute.
    pub immutable: bool,
}

/// The protection each file of a local seals place obtained, by key.
#[derive(Debug, Default)]
pub(super) struct Protections(Mutex<BTreeMap<String, SealProtection>>);

impl Protections {
    /// Notes the protection of the file of `key`.
    pub(super) fn note(&self, key: &str, protection: SealProtection) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.to_owned(), protection);
    }

    /// The protection of every file protected so far, by key.
    pub(super) fn all(&self) -> BTreeMap<String, SealProtection> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// Protects the flushed file at `path` as far as the operating system allows (OPS-2.11).
pub(super) fn protect(path: &Path) -> SealProtection {
    let read_only = make_read_only(path);
    SealProtection {
        read_only,
        deny_entry: deny_entry(path),
        immutable: immutable(path),
    }
}

/// Removes every write permission of the file at `path`.
fn make_read_only(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    let mut permissions = metadata.permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(path, permissions).is_ok()
}

#[cfg(windows)]
fn deny_entry(path: &Path) -> bool {
    accipiter_windows_acl::deny_writing_and_deleting(path).is_ok()
}

#[cfg(not(windows))]
const fn deny_entry(_path: &Path) -> bool {
    false
}

/// Runs the system command `program` with `flag` and `path`, without a shell and silently;
/// whether it succeeded.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn run(program: &str, flag: &str, path: &Path) -> bool {
    use std::process::{Command, Stdio};
    Command::new(program)
        .arg(flag)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(target_os = "macos")]
fn immutable(path: &Path) -> bool {
    run("chflags", "uchg", path)
}

#[cfg(target_os = "linux")]
fn immutable(path: &Path) -> bool {
    run("chattr", "+i", path)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
const fn immutable(_path: &Path) -> bool {
    false
}
