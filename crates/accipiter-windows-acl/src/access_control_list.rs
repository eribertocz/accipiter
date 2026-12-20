//! The entries of a discretionary access control list that may grant access, and whether one of
//! them lets another security identifier read the path (OPS-4.1).

use windows_sys::Win32::Foundation::{GENERIC_ALL, GENERIC_READ};
use windows_sys::Win32::Security::{ACE_INHERITED_OBJECT_TYPE_PRESENT, ACE_OBJECT_TYPE_PRESENT};
use windows_sys::Win32::Storage::FileSystem::FILE_READ_DATA;
use windows_sys::Win32::System::SystemServices::{
    ACCESS_ALLOWED_ACE_TYPE, ACCESS_ALLOWED_CALLBACK_ACE_TYPE,
    ACCESS_ALLOWED_CALLBACK_OBJECT_ACE_TYPE, ACCESS_ALLOWED_OBJECT_ACE_TYPE,
    ACCESS_DENIED_ACE_TYPE, ACCESS_DENIED_CALLBACK_ACE_TYPE,
    ACCESS_DENIED_CALLBACK_OBJECT_ACE_TYPE, ACCESS_DENIED_OBJECT_ACE_TYPE,
};

/// The rights that let a security identifier read a path (OPS-4.1).
const READ_RIGHTS: u32 = FILE_READ_DATA | GENERIC_READ | GENERIC_ALL;

/// The bytes of the header of an entry, `ACE_HEADER`.
const HEADER_BYTES: usize = 4;
/// The bytes of the access mask, which follows the header of every allow entry.
const MASK_BYTES: usize = 4;
/// The bytes of the flags of an object entry, which follow its mask.
const OBJECT_FLAGS_BYTES: usize = 4;
/// The bytes of one object type identifier (a GUID) of an object entry.
const OBJECT_TYPE_BYTES: usize = 16;

/// How an entry of one type is read, by its `AceType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EntryLayout {
    /// `ACCESS_ALLOWED_ACE_TYPE` or `ACCESS_ALLOWED_CALLBACK_ACE_TYPE`: the mask follows the
    /// header and the security identifier follows the mask.
    Allowed,
    /// `ACCESS_ALLOWED_OBJECT_ACE_TYPE` or `ACCESS_ALLOWED_CALLBACK_OBJECT_ACE_TYPE`: the mask
    /// follows the header, then the flags, then the object type identifiers the flags name, then
    /// the security identifier.
    AllowedObject,
    /// An access-denied entry of any of its four types: it grants nothing.
    Denied,
    /// Any other type, which a discretionary list is not expected to hold, or a type this crate
    /// does not read (`ACCESS_ALLOWED_COMPOUND_ACE_TYPE`): it is refused rather than ignored.
    Unknown,
}

/// The layout of an entry whose `AceType` is `entry_type`.
pub(crate) fn layout_of(entry_type: u8) -> EntryLayout {
    match u32::from(entry_type) {
        ACCESS_ALLOWED_ACE_TYPE | ACCESS_ALLOWED_CALLBACK_ACE_TYPE => EntryLayout::Allowed,
        ACCESS_ALLOWED_OBJECT_ACE_TYPE | ACCESS_ALLOWED_CALLBACK_OBJECT_ACE_TYPE => {
            EntryLayout::AllowedObject
        }
        ACCESS_DENIED_ACE_TYPE
        | ACCESS_DENIED_CALLBACK_ACE_TYPE
        | ACCESS_DENIED_OBJECT_ACE_TYPE
        | ACCESS_DENIED_CALLBACK_OBJECT_ACE_TYPE => EntryLayout::Denied,
        _ => EntryLayout::Unknown,
    }
}

/// The offset in bytes of the access mask of an allow entry, from the start of the entry.
pub(crate) const MASK_OFFSET: usize = HEADER_BYTES;

/// The offset in bytes of the flags of an allow object entry, from the start of the entry.
pub(crate) const OBJECT_FLAGS_OFFSET: usize = HEADER_BYTES + MASK_BYTES;

/// The offset in bytes of the security identifier of an allow entry of `layout`, from the start
/// of the entry; `flags` are the flags of an object entry and are not read for another layout.
/// `None` for a layout without a security identifier to read.
pub(crate) fn identifier_offset(layout: EntryLayout, flags: u32) -> Option<usize> {
    match layout {
        EntryLayout::Allowed => Some(HEADER_BYTES + MASK_BYTES),
        EntryLayout::AllowedObject => {
            let object_types = [ACE_OBJECT_TYPE_PRESENT, ACE_INHERITED_OBJECT_TYPE_PRESENT]
                .into_iter()
                .filter(|flag| flags & flag != 0)
                .count();
            Some(OBJECT_FLAGS_OFFSET + OBJECT_FLAGS_BYTES + object_types * OBJECT_TYPE_BYTES)
        }
        EntryLayout::Denied | EntryLayout::Unknown => None,
    }
}

/// The security identifier an allow entry grants its rights to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Trustee {
    /// The owner of the path.
    Owner,
    /// `SYSTEM`, `S-1-5-18`.
    System,
    /// `Administrators`, `S-1-5-32-544`.
    Administrators,
    /// Any other security identifier.
    Other,
}

/// One allow entry, of any allow type: the rights it grants and to whom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AllowedEntry {
    /// The access mask of the entry.
    pub(crate) mask: u32,
    /// The security identifier the entry names.
    pub(crate) trustee: Trustee,
}

/// One entry of the list that may grant access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    /// An allow entry, whatever its allow type.
    Allowed(AllowedEntry),
    /// An entry of a type that is not read, or whose security identifier would lie outside the
    /// entry: it is taken as a grant of read to another identifier, never ignored.
    Unknown,
}

/// The discretionary access control list of a path, without its access-denied entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AccessControlList {
    /// The path has no such list: everyone may read it.
    Absent,
    /// The entries of the list that may grant access, in order.
    Present(Vec<Entry>),
}

/// Whether the list lets a security identifier other than the owner, `SYSTEM` and
/// `Administrators` read the path (OPS-4.1). An entry of an unknown type counts as such a grant.
pub(crate) fn grants_read_to_others(list: &AccessControlList) -> bool {
    match list {
        AccessControlList::Absent => true,
        AccessControlList::Present(entries) => entries.iter().any(|entry| match entry {
            Entry::Allowed(allowed) => {
                allowed.trustee == Trustee::Other && allowed.mask & READ_RIGHTS != 0
            }
            Entry::Unknown => true,
        }),
    }
}

#[cfg(test)]
mod tests;
