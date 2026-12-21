//! The calls to the Windows security functions that read the owner and the discretionary access
//! control list of a path, and add to that list an entry that denies writing and deleting it:
//! the one module of the workspace with `unsafe` code (ENG-3.1).

use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    DENY_ACCESS, EXPLICIT_ACCESS_W, GetSecurityInfo, NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT,
    SetEntriesInAclW, SetSecurityInfo, TRUSTEE_IS_SID, TRUSTEE_IS_WELL_KNOWN_GROUP, TRUSTEE_W,
};
use windows_sys::Win32::Security::{
    ACE_HEADER, ACL, CreateWellKnownSid, DACL_SECURITY_INFORMATION, EqualSid, GetAce,
    IsWellKnownSid, NO_INHERITANCE, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_MAX_SID_SIZE, WinBuiltinAdministratorsSid, WinLocalSystemSid, WinWorldSid,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_APPEND_DATA, FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA,
    FILE_WRITE_EA, READ_CONTROL, WRITE_DAC,
};

use crate::access_control_list::{
    AccessControlList, AllowedEntry, Entry, EntryLayout, MASK_OFFSET, OBJECT_FLAGS_OFFSET, Trustee,
    identifier_offset, layout_of,
};

/// The bytes of the smallest security identifier: revision, count, authority, no sub-authority.
const MINIMUM_IDENTIFIER_BYTES: usize = 8;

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

/// The rights the entry of [`deny_writing_and_deleting`] denies: writing the data, the extended
/// attributes and the attributes, appending, and deleting (OPS-2.11).
const DENIED_RIGHTS: u32 =
    FILE_WRITE_DATA | FILE_APPEND_DATA | FILE_WRITE_EA | FILE_WRITE_ATTRIBUTES | DELETE;

/// Adds to the discretionary access control list of `path` an entry that denies everyone
/// (`S-1-1-0`) writing and deleting it, after following symbolic links (OPS-2.11).
pub(crate) fn deny_writing_and_deleting(path: &Path) -> io::Result<()> {
    let file = OpenOptions::new()
        .access_mode(READ_CONTROL | WRITE_DAC)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let current = SecurityDescriptor::of(&file)?;
    let mut everyone = everyone()?;
    let entry = EXPLICIT_ACCESS_W {
        grfAccessPermissions: DENIED_RIGHTS,
        grfAccessMode: DENY_ACCESS,
        grfInheritance: NO_INHERITANCE,
        Trustee: TRUSTEE_W {
            pMultipleTrustee: null_mut(),
            MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_WELL_KNOWN_GROUP,
            ptstrName: everyone.as_mut_ptr().cast(),
        },
    };
    let mut list: *mut ACL = null_mut();
    // SAFETY: `entry` is one valid entry whose identifier lives in `everyone` for the whole
    // call; the old list is the one inside `current`, alive for the call, or null; the out
    // pointer points to a local pointer.
    let status = unsafe { SetEntriesInAclW(1, &raw const entry, current.list, &raw mut list) };
    if status != ERROR_SUCCESS {
        return Err(system_error(status, "SetEntriesInAclW failed"));
    }
    // SAFETY: the handle belongs to `file`, open for `WRITE_DAC` and borrowed for the call;
    // `list` is the list `SetEntriesInAclW` just allocated; only the discretionary list is set.
    let status = unsafe {
        SetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            list,
            null_mut(),
        )
    };
    // SAFETY: `list` was allocated by `SetEntriesInAclW` for this call only and is freed once,
    // here, after its last use.
    unsafe {
        LocalFree(list.cast());
    }
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(system_error(status, "SetSecurityInfo failed"))
    }
}

/// The security identifier of everyone, `S-1-1-0`, in a buffer of the largest size one takes.
fn everyone() -> io::Result<[u8; SECURITY_MAX_SID_SIZE as usize]> {
    let mut everyone = [0_u8; SECURITY_MAX_SID_SIZE as usize];
    let mut size = SECURITY_MAX_SID_SIZE;
    // SAFETY: `everyone` is a writable buffer of `size` bytes, the largest a security identifier
    // takes; no domain is passed, as `WinWorldSid` needs none.
    let created = unsafe {
        CreateWellKnownSid(
            WinWorldSid,
            null_mut(),
            everyone.as_mut_ptr().cast(),
            &raw mut size,
        )
    };
    if created == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(everyone)
}

/// The error of the status `status` of a security function named in `what`.
fn system_error(status: u32, what: &'static str) -> io::Error {
    i32::try_from(status).map_or_else(|_| io::Error::other(what), io::Error::from_raw_os_error)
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
            return Err(system_error(status, "GetSecurityInfo failed"));
        }
        Ok(Self {
            descriptor,
            owner,
            list,
        })
    }

    /// The entries of the list that may grant access, or `Absent` when the path has no list.
    fn access_control_list(&self) -> io::Result<AccessControlList> {
        if self.list.is_null() {
            return Ok(AccessControlList::Absent);
        }
        // SAFETY: `list` is not null and points to the list inside `descriptor`, which lives as
        // long as `self`; the header of a list is an `ACL`.
        let count = unsafe { (*self.list).AceCount };
        let mut entries = Vec::new();
        for index in 0..count {
            if let Some(entry) = self.entry(u32::from(index))? {
                entries.push(entry);
            }
        }
        Ok(AccessControlList::Present(entries))
    }

    /// The entry at `index` of the list: an allow entry of any allow type, `Unknown` for a type
    /// that is not read or whose security identifier would not fit inside the entry, and `None`
    /// for an access-denied entry, which grants nothing.
    fn entry(&self, index: u32) -> io::Result<Option<Entry>> {
        let mut entry: *mut c_void = null_mut();
        // SAFETY: `list` is a valid list inside `descriptor` and `index` is below its entry count;
        // the out pointer points to a local pointer.
        if unsafe { GetAce(self.list, index, &raw mut entry) } == 0 || entry.is_null() {
            return Err(io::Error::last_os_error());
        }
        let entry = entry.cast::<u8>().cast_const();
        // SAFETY: `GetAce` returned a pointer to an entry inside the list, and every entry starts
        // with an `ACE_HEADER`; it is read without assuming alignment.
        let header = unsafe { entry.cast::<ACE_HEADER>().read_unaligned() };
        let size = usize::from(header.AceSize);
        let layout = layout_of(header.AceType);
        let flags = if layout == EntryLayout::AllowedObject {
            if OBJECT_FLAGS_OFFSET + size_of::<u32>() > size {
                return Ok(Some(Entry::Unknown));
            }
            // SAFETY: the type of the header says that the entry is an allow object entry, whose
            // flags follow its mask; they lie inside the entry, whose size was just checked, and
            // are read without assuming alignment.
            unsafe {
                entry
                    .add(OBJECT_FLAGS_OFFSET)
                    .cast::<u32>()
                    .read_unaligned()
            }
        } else {
            0
        };
        let Some(identifier_at) = identifier_offset(layout, flags) else {
            return Ok((layout == EntryLayout::Unknown).then_some(Entry::Unknown));
        };
        if identifier_at + MINIMUM_IDENTIFIER_BYTES > size {
            return Ok(Some(Entry::Unknown));
        }
        // SAFETY: every allow entry has its mask right after its header, inside the entry, whose
        // size is above the offset of its identifier; it is read without assuming alignment.
        let mask = unsafe { entry.add(MASK_OFFSET).cast::<u32>().read_unaligned() };
        // SAFETY: the security identifier starts at `identifier_at`, inside the entry, whose size
        // was just checked; only its address is taken.
        let identifier: PSID = unsafe { entry.add(identifier_at) }.cast_mut().cast();
        Ok(Some(Entry::Allowed(AllowedEntry {
            mask,
            trustee: self.trustee(identifier),
        })))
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
