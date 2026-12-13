//! What a manifest states about a publication and its tables, as the request path, the
//! executors and the receipt read it (MG-REQ-0253 to MG-REQ-0259, RCP-2.3 to RCP-2.8, EXD-4).
//!
//! The session component reads the manifest from the Mergus catalog and checks it against
//! schema v1; these facts are what it found there, unchanged. They name no engine of their own:
//! `engine` and the kind of the recipe are the texts of the manifest.

use accipiter_contracts::Timestamp;

use crate::clock::UtcTimestamp;

/// One entry of `catalogs[]` (MG-REQ-0254.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedCatalog {
    /// `engine`.
    pub engine: String,
    /// `location`: the attach string of the metadata catalog, without credentials.
    pub location: String,
    /// `snapshot_id`: the catalog version of the publication (MG-REQ-0253.7).
    pub snapshot_id: String,
    /// `data_path`: the directory or object-store prefix of its data files, when the manifest
    /// gives one (MG-REQ-0254.8, EXD-4.5).
    pub data_path: Option<String>,
}

/// One table of the manifest (MG-REQ-0253.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedTable {
    /// `name`: the logical name the receipt states (RCP-2.3).
    pub name: String,
    /// `physical`: the relation a plan names as a `source` (EXD-4.1).
    pub physical: String,
    /// `engine`: the engine it is read with.
    pub engine: String,
    /// `location`: where it is read from, without credentials.
    pub location: String,
    /// `encrypted`.
    pub encrypted: bool,
    /// `pin.kind`, as the manifest writes it (MG-REQ-0253.2).
    pub pin_kind: String,
    /// `pin.snapshot_id` (MG-REQ-0253.2).
    pub snapshot_id: Option<String>,
    /// `data_token`: the catalog version in which the table last changed (MG-REQ-0258).
    pub data_token: Option<String>,
    /// `live`, as the manifest writes it; see [`PublishedTable::is_live_table`].
    pub live: bool,
    /// The entry of `catalogs[]` whose `location` is the table's; `None` when no entry, or more
    /// than one, has that location (EXD-4.5).
    pub catalog: Option<PublishedCatalog>,
    /// `freshness.data_as_of`, as the manifest writes it (MG-REQ-0259).
    pub data_as_of: Option<String>,
    /// `freshness.fresh`, as the manifest writes it (MG-REQ-0259, MG-REQ-0366.5).
    pub fresh: Option<String>,
    /// `health.status` (MG-REQ-0259).
    pub health: String,
}

impl PublishedTable {
    /// Its version: its `data_token` when it is not live, and none for a live table, which
    /// Mergus marks `live = true` and gives no `data_token` (RCP-2.3).
    #[must_use]
    pub fn version(&self) -> Option<&str> {
        if self.live {
            return None;
        }
        self.data_token.as_deref()
    }

    /// Whether it is a live table: one without a version (RCP-2.3, SES-5.1).
    #[must_use]
    pub fn is_live_table(&self) -> bool {
        self.version().is_none()
    }
}

/// What a manifest states about its publication (MG-REQ-0253, MG-REQ-0255).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicationManifest {
    /// `published_at`.
    pub published_at: Timestamp,
    /// `readable_until`: the end of its rollback window (MG-REQ-0255).
    pub readable_until: UtcTimestamp,
    /// The tables, in the order of the manifest.
    pub tables: Vec<PublishedTable>,
}

impl PublicationManifest {
    /// The tables a plan read: those whose `physical` equals one of `sources`, each once, in the
    /// order of the manifest (RCP-2.3).
    pub fn tables_read<'a>(
        &'a self,
        sources: &'a std::collections::BTreeSet<String>,
    ) -> impl Iterator<Item = &'a PublishedTable> + 'a {
        self.tables
            .iter()
            .filter(move |table| sources.contains(&table.physical))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn table(name: &str, physical: &str, live: bool, token: Option<&str>) -> PublishedTable {
        PublishedTable {
            name: name.to_owned(),
            physical: physical.to_owned(),
            engine: "duckdb".to_owned(),
            location: "/lake/a.duckdb".to_owned(),
            encrypted: false,
            pin_kind: "live".to_owned(),
            snapshot_id: None,
            data_token: token.map(str::to_owned),
            live,
            catalog: None,
            data_as_of: None,
            fresh: None,
            health: "healthy".to_owned(),
        }
    }

    #[test]
    fn rcp_2_3_a_table_read_has_a_version_only_when_not_live_and_with_a_data_token() {
        assert_eq!(table("a", "p.a", false, Some("7")).version(), Some("7"));
        assert_eq!(table("a", "p.a", true, Some("7")).version(), None);
        assert_eq!(table("a", "p.a", false, None).version(), None);
    }

    #[test]
    fn rcp_2_3_the_tables_read_are_those_whose_physical_is_a_source() {
        let manifest = PublicationManifest {
            published_at: Timestamp::try_from("2026-11-28T06:00:00Z".to_owned()).unwrap(),
            readable_until: UtcTimestamp::from_unix_nanoseconds(0),
            tables: vec![
                table("sales", "gold.sales", false, Some("1")),
                table("customers", "gold.customers", true, None),
            ],
        };
        let sources = BTreeSet::from(["gold.customers".to_owned(), "other".to_owned()]);
        let read: Vec<&str> = manifest
            .tables_read(&sources)
            .map(|table| table.name.as_str())
            .collect();
        assert_eq!(read, ["customers"]);
    }
}
