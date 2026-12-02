//! The access-allowed entries of a discretionary access control list, and whether one of them
//! lets another security identifier read the path (OPS-4.1).

use windows_sys::Win32::Foundation::{GENERIC_ALL, GENERIC_READ};
use windows_sys::Win32::Storage::FileSystem::FILE_READ_DATA;

/// The rights that let a security identifier read a path (OPS-4.1).
const READ_RIGHTS: u32 = FILE_READ_DATA | GENERIC_READ | GENERIC_ALL;

/// The security identifier an access-allowed entry grants its rights to.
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

/// One access-allowed entry: the rights it grants and to whom.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AllowedEntry {
    /// The access mask of the entry.
    pub(crate) mask: u32,
    /// The security identifier the entry names.
    pub(crate) trustee: Trustee,
}

/// The discretionary access control list of a path, reduced to its access-allowed entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AccessControlList {
    /// The path has no such list: everyone may read it.
    Absent,
    /// The access-allowed entries of the list, in order.
    Present(Vec<AllowedEntry>),
}

/// Whether the list lets a security identifier other than the owner, `SYSTEM` and
/// `Administrators` read the path (OPS-4.1).
pub(crate) fn grants_read_to_others(list: &AccessControlList) -> bool {
    match list {
        AccessControlList::Absent => true,
        AccessControlList::Present(entries) => entries
            .iter()
            .any(|entry| entry.trustee == Trustee::Other && entry.mask & READ_RIGHTS != 0),
    }
}

#[cfg(test)]
mod tests {
    use super::{AccessControlList, AllowedEntry, Trustee, grants_read_to_others};
    use windows_sys::Win32::Foundation::{GENERIC_ALL, GENERIC_READ, GENERIC_WRITE};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_WRITE_DATA, READ_CONTROL,
    };

    fn list(entries: &[(u32, Trustee)]) -> AccessControlList {
        AccessControlList::Present(
            entries
                .iter()
                .map(|&(mask, trustee)| AllowedEntry { mask, trustee })
                .collect(),
        )
    }

    #[test]
    fn ops_4_1_a_path_without_a_list_is_readable_by_everyone() {
        assert!(grants_read_to_others(&AccessControlList::Absent));
    }

    #[test]
    fn ops_4_1_owner_system_and_administrators_may_read() {
        for trustee in [Trustee::Owner, Trustee::System, Trustee::Administrators] {
            let rights = FILE_READ_DATA | GENERIC_READ | GENERIC_ALL;
            assert!(!grants_read_to_others(&list(&[(rights, trustee)])));
        }
        assert!(!grants_read_to_others(&list(&[])));
    }

    #[test]
    fn ops_4_1_each_read_right_to_another_identifier_is_refused() {
        for rights in [FILE_READ_DATA, GENERIC_READ, GENERIC_ALL] {
            let entries = [(GENERIC_ALL, Trustee::Owner), (rights, Trustee::Other)];
            assert!(grants_read_to_others(&list(&entries)), "{rights:#x}");
        }
    }

    #[test]
    fn ops_4_1_other_rights_to_another_identifier_are_accepted() {
        for rights in [
            FILE_WRITE_DATA,
            GENERIC_WRITE,
            READ_CONTROL,
            FILE_READ_ATTRIBUTES,
        ] {
            assert!(
                !grants_read_to_others(&list(&[(rights, Trustee::Other)])),
                "{rights:#x}"
            );
        }
    }
}
