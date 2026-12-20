use super::{
    AccessControlList, AllowedEntry, Entry, EntryLayout, Trustee, grants_read_to_others,
    identifier_offset, layout_of,
};
use windows_sys::Win32::Foundation::{GENERIC_ALL, GENERIC_READ, GENERIC_WRITE};
use windows_sys::Win32::Security::{ACE_INHERITED_OBJECT_TYPE_PRESENT, ACE_OBJECT_TYPE_PRESENT};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_WRITE_DATA, READ_CONTROL,
};
use windows_sys::Win32::System::SystemServices::{
    ACCESS_ALLOWED_ACE_TYPE, ACCESS_ALLOWED_CALLBACK_ACE_TYPE,
    ACCESS_ALLOWED_CALLBACK_OBJECT_ACE_TYPE, ACCESS_ALLOWED_COMPOUND_ACE_TYPE,
    ACCESS_ALLOWED_OBJECT_ACE_TYPE, ACCESS_DENIED_ACE_TYPE, ACCESS_DENIED_CALLBACK_ACE_TYPE,
    ACCESS_DENIED_CALLBACK_OBJECT_ACE_TYPE, ACCESS_DENIED_OBJECT_ACE_TYPE, SYSTEM_AUDIT_ACE_TYPE,
    SYSTEM_MANDATORY_LABEL_ACE_TYPE,
};

fn list(entries: &[(u32, Trustee)]) -> AccessControlList {
    AccessControlList::Present(
        entries
            .iter()
            .map(|&(mask, trustee)| Entry::Allowed(AllowedEntry { mask, trustee }))
            .collect(),
    )
}

/// The `AceType` byte of `entry_type`.
fn type_byte(entry_type: u32) -> u8 {
    u8::try_from(entry_type).unwrap()
}

/// Whether an entry of `entry_type` granting `GENERIC_READ` to another identifier is reported
/// as a grant of read to others, the entry read as the reader reads its type.
fn read_grant_reported(entry_type: u32) -> bool {
    let entry = match layout_of(type_byte(entry_type)) {
        EntryLayout::Allowed | EntryLayout::AllowedObject => Some(Entry::Allowed(AllowedEntry {
            mask: GENERIC_READ,
            trustee: Trustee::Other,
        })),
        EntryLayout::Denied => None,
        EntryLayout::Unknown => Some(Entry::Unknown),
    };
    grants_read_to_others(&AccessControlList::Present(entry.into_iter().collect()))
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

#[test]
fn ops_4_1_an_access_allowed_entry_grants_read() {
    assert_eq!(
        layout_of(type_byte(ACCESS_ALLOWED_ACE_TYPE)),
        EntryLayout::Allowed
    );
    assert_eq!(identifier_offset(EntryLayout::Allowed, u32::MAX), Some(8));
    assert!(read_grant_reported(ACCESS_ALLOWED_ACE_TYPE));
}

#[test]
fn ops_4_1_an_access_allowed_callback_entry_grants_read() {
    assert_eq!(
        layout_of(type_byte(ACCESS_ALLOWED_CALLBACK_ACE_TYPE)),
        EntryLayout::Allowed
    );
    assert!(read_grant_reported(ACCESS_ALLOWED_CALLBACK_ACE_TYPE));
}

#[test]
fn ops_4_1_an_access_allowed_object_entry_grants_read() {
    assert_eq!(
        layout_of(type_byte(ACCESS_ALLOWED_OBJECT_ACE_TYPE)),
        EntryLayout::AllowedObject
    );
    assert!(read_grant_reported(ACCESS_ALLOWED_OBJECT_ACE_TYPE));
}

#[test]
fn ops_4_1_an_access_allowed_callback_object_entry_grants_read() {
    assert_eq!(
        layout_of(type_byte(ACCESS_ALLOWED_CALLBACK_OBJECT_ACE_TYPE)),
        EntryLayout::AllowedObject
    );
    assert!(read_grant_reported(ACCESS_ALLOWED_CALLBACK_OBJECT_ACE_TYPE));
}

#[test]
fn ops_4_1_the_identifier_of_an_object_entry_follows_the_object_types_its_flags_name() {
    let object = EntryLayout::AllowedObject;
    assert_eq!(identifier_offset(object, 0), Some(12));
    assert_eq!(identifier_offset(object, ACE_OBJECT_TYPE_PRESENT), Some(28));
    assert_eq!(
        identifier_offset(object, ACE_INHERITED_OBJECT_TYPE_PRESENT),
        Some(28)
    );
    let both = ACE_OBJECT_TYPE_PRESENT | ACE_INHERITED_OBJECT_TYPE_PRESENT;
    assert_eq!(identifier_offset(object, both), Some(44));
}

#[test]
fn ops_4_1_an_access_denied_entry_of_any_type_grants_nothing() {
    for entry_type in [
        ACCESS_DENIED_ACE_TYPE,
        ACCESS_DENIED_CALLBACK_ACE_TYPE,
        ACCESS_DENIED_OBJECT_ACE_TYPE,
        ACCESS_DENIED_CALLBACK_OBJECT_ACE_TYPE,
    ] {
        assert_eq!(
            layout_of(type_byte(entry_type)),
            EntryLayout::Denied,
            "{entry_type}"
        );
        assert!(!read_grant_reported(entry_type), "{entry_type}");
    }
    assert_eq!(identifier_offset(EntryLayout::Denied, 0), None);
}

#[test]
fn ops_4_1_a_compound_entry_is_refused() {
    assert_eq!(
        layout_of(type_byte(ACCESS_ALLOWED_COMPOUND_ACE_TYPE)),
        EntryLayout::Unknown
    );
    assert!(read_grant_reported(ACCESS_ALLOWED_COMPOUND_ACE_TYPE));
}

#[test]
fn ops_4_1_an_unknown_entry_type_is_refused_rather_than_ignored() {
    for entry_type in [SYSTEM_AUDIT_ACE_TYPE, SYSTEM_MANDATORY_LABEL_ACE_TYPE, 200] {
        assert_eq!(
            layout_of(type_byte(entry_type)),
            EntryLayout::Unknown,
            "{entry_type}"
        );
        assert!(read_grant_reported(entry_type), "{entry_type}");
    }
    assert_eq!(identifier_offset(EntryLayout::Unknown, 0), None);
    let mixed = AccessControlList::Present(vec![
        Entry::Allowed(AllowedEntry {
            mask: GENERIC_ALL,
            trustee: Trustee::Owner,
        }),
        Entry::Unknown,
    ]);
    assert!(grants_read_to_others(&mixed));
}
