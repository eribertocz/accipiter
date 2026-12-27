//! The personal columns a manifest declares (MG-REQ-1037), as the audit log reads them to mask
//! the values of filters and the catalog to mark its elements (AUD-4.5, AUD-4.9, DIS-1.5a).

use std::collections::{BTreeMap, BTreeSet};

use super::manifest::entry_of_source;

/// For each table of a manifest, by its `name`, the columns its member `pii` lists, as the
/// manifest writes them, whatever their labels: `pii`, `pseudonymized` or both (AUD-4.5). A
/// table without the member `pii` is present with no column (MG-REQ-1037.1, AUD-4.9).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PersonalColumns {
    tables: BTreeMap<String, BTreeSet<String>>,
}

impl PersonalColumns {
    /// No table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the table `name` with its personal columns `columns`, possibly none.
    pub fn add_table(&mut self, name: &str, columns: impl IntoIterator<Item = String>) {
        self.tables
            .entry(name.to_owned())
            .or_default()
            .extend(columns);
    }

    /// The personal columns of each table, by its `name`.
    #[must_use]
    pub const fn tables(&self) -> &BTreeMap<String, BTreeSet<String>> {
        &self.tables
    }

    /// The personal columns of the table that `source` names, as the manifest writes them;
    /// `None` when no table of the manifest has that `name` (AUD-4.5, AUD-4.9).
    #[must_use]
    pub fn of_table(&self, source: &str) -> Option<&BTreeSet<String>> {
        entry_of_source(
            self.tables
                .iter()
                .map(|(name, columns)| (name.as_str(), columns)),
            source,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aud_4_9_a_table_without_pii_is_known_and_has_no_personal_column() {
        let mut columns = PersonalColumns::new();
        columns.add_table("gold.orders", ["email".to_owned()]);
        columns.add_table("gold.events", []);
        assert_eq!(
            columns.of_table("gold.orders"),
            Some(&BTreeSet::from(["email".to_owned()]))
        );
        assert_eq!(columns.of_table("gold.events"), Some(&BTreeSet::new()));
        assert_eq!(columns.of_table("gold.other"), None);
    }
}
