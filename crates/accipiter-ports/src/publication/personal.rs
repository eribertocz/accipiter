//! The personal columns a manifest declares (MG-REQ-1037), as the audit log reads them to mask
//! the values of filters (AUD-4.5, AUD-4.9).

use std::collections::{BTreeMap, BTreeSet};

/// For each table of a manifest, by its `physical`, the columns its member `pii` lists, as the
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

    /// Adds the table `physical` with its personal columns `columns`, possibly none.
    pub fn add_table(&mut self, physical: &str, columns: impl IntoIterator<Item = String>) {
        self.tables
            .entry(physical.to_owned())
            .or_default()
            .extend(columns);
    }

    /// The personal columns of the table `physical`, as the manifest writes them; `None` when no
    /// table of the manifest has that `physical`.
    #[must_use]
    pub fn of_table(&self, physical: &str) -> Option<&BTreeSet<String>> {
        self.tables.get(physical)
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
