//! Under what a result is stored, and the versions it was computed from.

/// The engine that computes a result: entries are looked up and stored only in the partition of
/// their engine (CCH-1.3a).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CachePartition {
    /// The dialect of the engine.
    pub dialect: String,
    /// Its exact version.
    pub engine_version: String,
}

/// The place of a result: `cache_key.key` as the compiler gives it, never shortened, combined nor
/// derived, within the partition of its engine (CCH-1.3, CCH-1.3a).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResultKey {
    /// The partition.
    pub partition: CachePartition,
    /// `cache_key.key`.
    pub key: String,
}

/// One version of one table. Versions are compared whole: the same token in another table is
/// another version (CCH-2.4c).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DataVersion {
    /// The `name` of the table in the manifest.
    pub table: String,
    /// Its `data_token`.
    pub token: String,
}

/// The list of versions of a result, sorted by table, each once (CCH-2.4c).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct DataVersions(Vec<DataVersion>);

impl DataVersions {
    /// The versions, in order.
    #[must_use]
    pub fn as_slice(&self) -> &[DataVersion] {
        &self.0
    }
}

impl FromIterator<DataVersion> for DataVersions {
    fn from_iter<I: IntoIterator<Item = DataVersion>>(versions: I) -> Self {
        let mut versions: Vec<DataVersion> = versions.into_iter().collect();
        versions.sort_unstable();
        versions.dedup();
        Self(versions)
    }
}

/// The versions of what a plan reads, as far as they are known.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadVersions {
    /// The versions known.
    pub known: DataVersions,
    /// Whether they are all: `false` when a relation has no version, such as a live table, or is
    /// not known.
    pub complete: bool,
}

impl ReadVersions {
    /// The list of versions a result is stored with: only a complete one (CCH-2.4c).
    #[must_use]
    pub fn stored(&self) -> Option<&DataVersions> {
        self.complete.then_some(&self.known)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(table: &str, token: &str) -> DataVersion {
        DataVersion {
            table: table.to_owned(),
            token: token.to_owned(),
        }
    }

    // Covers: behavior/cache.md#42
    #[test]
    fn cch_2_4c_the_versions_are_whole_pairs_sorted_by_table_each_once() {
        let versions: DataVersions = [
            version("sales", "7"),
            version("customers", "7"),
            version("sales", "7"),
        ]
        .into_iter()
        .collect();
        assert_eq!(
            versions.as_slice(),
            [version("customers", "7"), version("sales", "7")]
        );
    }
}
