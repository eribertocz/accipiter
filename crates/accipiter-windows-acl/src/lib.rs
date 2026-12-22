//! Read the access control list of a path on Windows: whether a security identifier other than
//! the owner of the path, `SYSTEM` and `Administrators` may read it (OPS-4.1, TEC-1.7); and add
//! to it an entry that denies everyone writing and deleting a seal file (OPS-2.11).
//!
//! This is the one crate of the workspace allowed to use `unsafe` (ENG-3.1, decision 0064): the
//! root denies it and only the module that calls the Windows security functions allows it. The
//! crate holds code on Windows only; on every other target it is empty.
//!
//! On Windows, the secrets check asks whether an identity other than the owner may read a path:
//!
//! ```
//! # #[cfg(windows)]
//! # fn main() -> std::io::Result<()> {
//! let readable = accipiter_windows_acl::is_readable_by_others(&std::env::temp_dir())?;
//! # let _ = readable;
//! # Ok(())
//! # }
//! # #[cfg(not(windows))]
//! # fn main() {}
//! ```

#![deny(unsafe_code)]

#[cfg(windows)]
mod access_control_list;
#[cfg(windows)]
#[allow(
    unsafe_code,
    reason = "ENG-3.1: the one module that calls the Windows security functions; each unsafe block states why it is sound"
)]
mod security_descriptor;

/// Whether a security identifier other than the owner of `path`, `SYSTEM` (`S-1-5-18`) and
/// `Administrators` (`S-1-5-32-544`) may read `path` (OPS-4.1).
///
/// `path` is read after following symbolic links. It may be read by another identifier when its
/// discretionary access control list has an allow entry, of any allow type (plain, callback,
/// object or callback object), granting `FILE_READ_DATA`, `GENERIC_READ` or `GENERIC_ALL` to that
/// identifier, or when it has no such list at all. An entry of a type that is not read, neither
/// allow nor deny, counts as such a grant: it is refused rather than ignored.
///
/// # Errors
///
/// The error of the system when `path` cannot be opened or its security descriptor cannot be
/// read.
#[cfg(windows)]
pub fn is_readable_by_others(path: &std::path::Path) -> std::io::Result<bool> {
    security_descriptor::read_access_control_list(path)
        .map(|list| access_control_list::grants_read_to_others(&list))
}

/// Adds to the discretionary access control list of `path` an entry that denies everyone
/// (`S-1-1-0`) writing, appending to and deleting it (OPS-2.11). The owner of the path can still
/// remove the entry: it stops a mistake or another program, not the owner of the computer.
///
/// # Errors
///
/// The error of the system when `path` cannot be opened to change its list, or the list cannot
/// be changed.
#[cfg(windows)]
pub fn deny_writing_and_deleting(path: &std::path::Path) -> std::io::Result<()> {
    security_descriptor::deny_writing_and_deleting(path)
}
