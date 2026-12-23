//! The names of the shared tier in the work place (CCH-3.2, CCH-5.4).

use accipiter_ports::{CachePartition, ObjectKey, ResultKey};

/// The folder of the entries.
const ENTRIES: &str = "cache";

/// The folder of the passes that keep the size of the tier.
const PASSES: &str = "cache-passes";

/// How many parts the folder of an entry has: `cache`, dialect, engine version, and format with
/// key identifier.
const FOLDER_PARTS: usize = 4;

/// The names of the entries of one format and one encryption key.
#[derive(Debug, Clone)]
pub(crate) struct Names {
    /// `<format>-<key identifier>`.
    form: String,
}

impl Names {
    /// The names for the format `format` and the key identified by `key_identifier`.
    pub(crate) fn new(format: u8, key_identifier: [u8; 8]) -> Self {
        let identifier = u64::from_be_bytes(key_identifier);
        Self {
            form: format!("{format}-{identifier:016x}"),
        }
    }

    /// The object of the entry of `key`, or `None` when it has no place in the tier: one of its
    /// parts would name another folder.
    pub(crate) fn entry(&self, key: &ResultKey) -> Option<ObjectKey> {
        let CachePartition {
            dialect,
            engine_version,
        } = &key.partition;
        let parts = [ENTRIES, dialect, engine_version, &self.form, &key.key];
        let whole = parts.iter().all(|part| !part.contains('/'));
        whole.then(|| ObjectKey::new(&parts.join("/"))).flatten()
    }

    /// How the folders end where this replica writes the entries of `engine_version`.
    pub(crate) fn end_of_folder(&self, engine_version: &str) -> String {
        format!("/{engine_version}/{}", self.form)
    }
}

/// The folder of every entry.
pub(crate) fn entries() -> Option<ObjectKey> {
    ObjectKey::new(ENTRIES)
}

/// The folder of every pass.
pub(crate) fn passes() -> Option<ObjectKey> {
    ObjectKey::new(PASSES)
}

/// The object `name` of the pass of `period`.
pub(crate) fn of_pass(period: &str, name: &str) -> Option<ObjectKey> {
    ObjectKey::new(&format!("{PASSES}/{period}/{name}"))
}

/// The folder of the dialect, engine version, format and key that the entry `key` is in.
pub(crate) fn folder_of(key: &ObjectKey) -> &str {
    let text = key.as_str();
    let end = text.match_indices('/').nth(FOLDER_PARTS - 1);
    end.and_then(|(end, _)| text.get(..end)).unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(dialect: &str, engine_version: &str, key: &str) -> ResultKey {
        ResultKey {
            partition: CachePartition {
                dialect: dialect.to_owned(),
                engine_version: engine_version.to_owned(),
            },
            key: key.to_owned(),
        }
    }

    #[test]
    fn cch_3_2_the_name_has_the_partition_the_format_the_key_identifier_and_the_key() {
        let names = Names::new(1, [0, 0xab, 1, 2, 3, 4, 5, 0xff]);
        let entry = names.entry(&key("test", "1.5.4", "abc")).unwrap();
        assert_eq!(entry.as_str(), "cache/test/1.5.4/1-00ab0102030405ff/abc");
        assert_eq!(folder_of(&entry), "cache/test/1.5.4/1-00ab0102030405ff");
        assert!(folder_of(&entry).ends_with(&names.end_of_folder("1.5.4")));
        assert!(entry.is_under(&entries().unwrap()) && !entry.is_under(&passes().unwrap()));
    }

    #[test]
    fn cch_3_2_a_part_that_names_another_folder_has_no_place() {
        let names = Names::new(1, [0; 8]);
        for outside in [
            key("a/b", "1", "k"),
            key("a", "1/2", "k"),
            key("a", "1", "k/l"),
            key("a", "..", "k"),
            key("a", "1", ""),
            key("a", "1", ".k"),
        ] {
            assert_eq!(names.entry(&outside), None, "{outside:?}");
        }
    }
}
