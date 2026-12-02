//! The calls to the Windows security functions that read the owner and the discretionary access
//! control list of a path: the one module of the workspace with `unsafe` code (ENG-3.1).

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, LocalFree};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, EqualSid, GetAce,
    IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    WinBuiltinAdministratorsSid, WinLocalSystemSid,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, READ_CONTROL};
use windows_sys::Win32::System::SystemServices::ACCESS_ALLOWED_ACE_TYPE;

use crate::access_control_list::{AccessControlList, AllowedEntry, Trustee};

/// Reads the discretionary access control list of `path`, after following symbolic links.
///
/// The path is opened only to read its security descriptor (`READ_CONTROL`); a directory needs
/// `FILE_FLAG_BACKUP_SEMANTICS` to be opened at all.
pub(crate) fn read_access_control_list(path: &Path) -> io::Result<AccessControlList> {
    let file = OpenOptions::new()
        .access_mode(READ_CONTROL)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    SecurityDescriptor::of(&file)?.access_control_list()
}

/// The owner and the discretionary access control list of an open file, in the security
/// descriptor the system allocated for them. The descriptor is freed when this value is dropped.
struct SecurityDescriptor {
    /// The descriptor, allocated by `GetSecurityInfo` and freed with `LocalFree`.
    descriptor: PSECURITY_DESCRIPTOR,
    /// The owner, inside `descriptor`, or null when the descriptor names none.
    owner: PSID,
    /// The discretionary access control list, inside `descriptor`, or null when there is none.
    list: *const ACL,
}

impl SecurityDescriptor {
    /// Reads the owner and the discretionary access control list of `file`.
    fn of(file: &File) -> io::Result<Self> {
        let mut owner: PSID = null_mut();
        let mut list: *mut ACL = null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = null_mut();
        // SAFETY: the handle belongs to `file`, which is open for `READ_CONTROL` and borrowed for
        // the whole call. Each out pointer points to a local of the type the function writes; the
        // group and the system list are not requested, so their pointers are null as allowed.
        let status = unsafe {
            GetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &raw mut owner,
                null_mut(),
                &raw mut list,
                null_mut(),
                &raw mut descriptor,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(i32::try_from(status).map_or_else(
                |_| io::Error::other("GetSecurityInfo failed"),
                io::Error::from_raw_os_error,
            ));
        }
        Ok(Self {
            descriptor,
            owner,
            list,
        })
    }

    /// The access-allowed entries of the list, or `Absent` when the path has no list.
    fn access_control_list(&self) -> io::Result<AccessControlList> {
        if self.list.is_null() {
            return Ok(AccessControlList::Absent);
        }
        // SAFETY: `list` is not null and points to the list inside `descriptor`, which lives as
        // long as `self`; the header of a list is an `ACL`.
        let count = unsafe { (*self.list).AceCount };
        let mut entries = Vec::new();
        for index in 0..count {
            if let Some(entry) = self.allowed_entry(u32::from(index))? {
                entries.push(entry);
            }
        }
        Ok(AccessControlList::Present(entries))
    }

    /// The entry at `index` of the list when it is an access-allowed entry, `None` otherwise.
    fn allowed_entry(&self, index: u32) -> io::Result<Option<AllowedEntry>> {
        let mut entry: *mut c_void = null_mut();
        // SAFETY: `list` is a valid list inside `descriptor` and `index` is below its entry count;
        // the out pointer points to a local pointer.
        if unsafe { GetAce(self.list, index, &raw mut entry) } == 0 || entry.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `GetAce` returned a pointer to an entry inside the list, and every entry starts
        // with an `ACE_HEADER`; it is read without assuming alignment.
        let header = unsafe { entry.cast::<ACE_HEADER>().read_unaligned() };
        if u32::from(header.AceType) != ACCESS_ALLOWED_ACE_TYPE {
            return Ok(None);
        }
        let allowed = entry.cast::<ACCESS_ALLOWED_ACE>();
        // SAFETY: the type of the header says that the entry is an `ACCESS_ALLOWED_ACE`, so its
        // mask follows the header; it is read without assuming alignment.
        let mask = unsafe { (&raw const (*allowed).Mask).read_unaligned() };
        // SAFETY: the security identifier of an `ACCESS_ALLOWED_ACE` starts at `SidStart`, inside
        // the entry; only its address is taken.
        let identifier: PSID = unsafe { &raw const (*allowed).SidStart }.cast_mut().cast();
        Ok(Some(AllowedEntry {
            mask,
            trustee: self.trustee(identifier),
        }))
    }

    /// Who `identifier`, a security identifier inside the list, is.
    fn trustee(&self, identifier: PSID) -> Trustee {
        // SAFETY: `identifier` and `owner` are valid security identifiers inside `descriptor`,
        // which lives as long as `self`; `owner` is checked not to be null first.
        if !self.owner.is_null() && unsafe { EqualSid(identifier, self.owner) } != 0 {
            return Trustee::Owner;
        }
        // SAFETY: `identifier` is a valid security identifier inside `descriptor`.
        if unsafe { IsWellKnownSid(identifier, WinLocalSystemSid) } != 0 {
            return Trustee::System;
        }
        // SAFETY: `identifier` is a valid security identifier inside `descriptor`.
        if unsafe { IsWellKnownSid(identifier, WinBuiltinAdministratorsSid) } != 0 {
            return Trustee::Administrators;
        }
        Trustee::Other
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        // SAFETY: `descriptor` was allocated by `GetSecurityInfo` for this value only, and it is
        // freed once, here; `owner` and `list` point into it and are not used afterwards.
        unsafe {
            LocalFree(self.descriptor);
        }
    }
}
