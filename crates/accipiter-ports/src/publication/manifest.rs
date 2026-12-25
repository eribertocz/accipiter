//! What a manifest states about a publication and its tables, as the request path, the
//! executors and the receipt read it (MG-REQ-0253 to MG-REQ-0259, RCP-2.3 to RCP-2.8, EXD-4).
//!
//! The session component reads the manifest from the Mergus catalog and checks it against
//! schema v1; these facts are what it found there, unchanged. They name no engine of their own:
//! `engine` and the kind of the recipe are the texts of the manifest.

use std::collections::{BTreeMap, BTreeSet};

use accipiter_contracts::Timestamp;

use super::table_name::TableName;
use crate::cache::DataVersion;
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

/// The kind of the recipe of a table, `pin.kind` (MG-REQ-0253.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinKind {
    /// `ducklake_snapshot`.
    DucklakeSnapshot,
    /// `iceberg_snapshot`.
    IcebergSnapshot,
    /// `delta_version`.
    DeltaVersion,
    /// `parquet_files`.
    ParquetFiles,
    /// `connect`.
    Connect,
    /// `clickhouse_table`: a table of another engine's executor.
    OtherEngineTable,
    /// `live`.
    Live,
}

impl PinKind {
    /// The kind whose `pin.kind` is `text`, or `None` for a text schema v1 does not allow.
    #[must_use]
    pub fn from_text(text: &str) -> Option<Self> {
        Some(match text {
            "ducklake_snapshot" => Self::DucklakeSnapshot,
            "iceberg_snapshot" => Self::IcebergSnapshot,
            "delta_version" => Self::DeltaVersion,
            "parquet_files" => Self::ParquetFiles,
            "connect" => Self::Connect,
            "clickhouse_table" => Self::OtherEngineTable,
            "live" => Self::Live,
            _ => return None,
        })
    }
}

/// The version of a table, the one definition of a live table (RCP-2.3, SES-5.1): a table has
/// a version when its manifest entry has `live = false` and a `data_token`; any other table is a
/// live table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableVersion {
    /// `live = false` and a `data_token`: the catalog version in which the table last changed
    /// (MG-REQ-0258).
    DataToken(String),
    /// `live = true`, or no `data_token`.
    Live,
}

impl TableVersion {
    /// The version of a manifest entry whose `live` is `live` and whose `data_token` is
    /// `data_token` (RCP-2.3).
    #[must_use]
    pub fn from_manifest(live: bool, data_token: Option<String>) -> Self {
        match data_token {
            Some(token) if !live => Self::DataToken(token),
            _ => Self::Live,
        }
    }

    /// The `data_token`, or `None` for a live table.
    #[must_use]
    pub fn data_token(&self) -> Option<&str> {
        match self {
            Self::DataToken(token) => Some(token),
            Self::Live => None,
        }
    }
}

/// The recipe of a table and its version: `pin.kind`, `pin.snapshot_id`, and the version that
/// `live` and `data_token` give it (MG-REQ-0253.2, RCP-2.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TablePin {
    /// `pin.kind`: how the executor reads the table.
    pub kind: PinKind,
    /// `pin.snapshot_id`: the catalog version the table is pinned to.
    pub snapshot_id: Option<String>,
    /// Its version, which the executor checks and the receipt states.
    pub version: TableVersion,
}

impl TablePin {
    /// The pin of a live table: `pin.kind = "live"`, no snapshot, no version.
    #[must_use]
    pub const fn live() -> Self {
        Self {
            kind: PinKind::Live,
            snapshot_id: None,
            version: TableVersion::Live,
        }
    }
}

/// `health.status` (MG-REQ-0253.3, MG-REQ-0259).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TableHealth {
    /// `healthy`: no warning.
    Healthy,
    /// `stale`.
    Stale,
    /// `degraded`.
    Degraded,
}

impl TableHealth {
    /// The status whose text is `text`, or `None` for a text schema v1 does not allow.
    #[must_use]
    pub fn from_text(text: &str) -> Option<Self> {
        Some(match text {
            "healthy" => Self::Healthy,
            "stale" => Self::Stale,
            "degraded" => Self::Degraded,
            _ => return None,
        })
    }
}

/// One table of the manifest (MG-REQ-0253.1), the one type the session component reads, the
/// executors read and the receipt states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedTable {
    /// `name`: the logical name, which a plan writes as a `source` and the receipt states
    /// (EXD-4.1, RCP-2.3).
    pub name: String,
    /// `physical`: the relation its rows are read from. It says only where to read, and finds no
    /// table (EXD-4.1, EXD-4.1b).
    pub physical: String,
    /// `engine`: the engine it is read with.
    pub engine: String,
    /// `location`: where it is read from, without credentials.
    pub location: String,
    /// `encrypted`.
    pub encrypted: bool,
    /// `pin` and the version (MG-REQ-0253.2, RCP-2.3).
    pub pin: TablePin,
    /// The entry of `catalogs[]` whose `location` is the table's; `None` when no entry, or more
    /// than one, has that location (EXD-4.5).
    pub catalog: Option<PublishedCatalog>,
    /// `freshness.data_as_of`, as the manifest writes it (MG-REQ-0259).
    pub data_as_of: Option<String>,
    /// `freshness.fresh`, as the manifest writes it (MG-REQ-0259, MG-REQ-0366.5).
    pub fresh: Option<String>,
    /// `health.status` (MG-REQ-0259).
    pub health: TableHealth,
}

impl PublishedTable {
    /// A healthy live table that is not encrypted, named `name`, read with `engine` from
    /// `location`: its `physical` is its `name` (EXD-4.1a), and it has no snapshot, no version,
    /// no catalog and no freshness.
    #[must_use]
    pub fn live(name: String, engine: String, location: String) -> Self {
        Self {
            physical: name.clone(),
            name,
            engine,
            location,
            encrypted: false,
            pin: TablePin::live(),
            catalog: None,
            data_as_of: None,
            fresh: None,
            health: TableHealth::Healthy,
        }
    }

    /// The table of `tables` that the relation `source` of a plan names: the one whose `name` is
    /// `source`, never the one whose `physical` is (EXD-4.1, RCP-2.3).
    #[must_use]
    pub fn of_source<'a>(tables: &'a [Self], source: &str) -> Option<&'a Self> {
        entry_of_source(
            tables.iter().map(|table| (table.name.as_str(), table)),
            source,
        )
    }

    /// The relations a plan needs (EXD-4.1, RCP-2.3), one definition for the executor and the
    /// receipt: `inputs`, the sources of its `lineage[].physical_inputs`, and `versions`, those
    /// of its `cache_key.data_versions`, which also lists a relation read without any of its
    /// columns; `None` when the plan is tied to no version.
    pub fn needed_sources<'a>(
        inputs: impl IntoIterator<Item = &'a str>,
        versions: Option<impl IntoIterator<Item = &'a str>>,
    ) -> BTreeSet<String> {
        inputs
            .into_iter()
            .chain(versions.into_iter().flatten())
            .map(str::to_owned)
            .collect()
    }

    /// The data source the relation `relation` of a plan is read from: the first part of a name of
    /// three parts, without its quotes, or `data_source`, that of the plan, for any other
    /// (EXD-4.1, EXD-4.11). It is
    /// the name of its limits and of its circuit breaker (LIM-9.1a).
    #[must_use]
    pub fn data_source_of(relation: &str, data_source: &str) -> String {
        TableName::read(relation)
            .and_then(|name| name.database)
            .unwrap_or_else(|| data_source.to_owned())
    }

    /// Its version: its `data_token` when it has one and `live = false`, and none for a live
    /// table (RCP-2.3).
    #[must_use]
    pub fn version(&self) -> Option<&str> {
        self.pin.version.data_token()
    }

    /// Its `name` with its version, as the cache compares them (CCH-2.4c); `None` for a live
    /// table.
    #[must_use]
    pub fn data_version(&self) -> Option<DataVersion> {
        Some(DataVersion {
            table: self.name.clone(),
            token: self.version()?.to_owned(),
        })
    }

    /// The target of its `fresh` in seconds, as [`fresh_seconds`] reads it.
    #[must_use]
    pub fn target_seconds(&self) -> Option<u64> {
        u64::try_from(fresh_seconds(self.fresh.as_deref()?)?).ok()
    }

    /// Whether it is a live table: one without a version (RCP-2.3, SES-5.1).
    #[must_use]
    pub fn is_live_table(&self) -> bool {
        self.version().is_none()
    }
}

/// The seconds of `fresh` in the grammar of Mergus (MG-REQ-0366.5): a positive integer in ASCII
/// decimal digits, without sign or leading zero, then exactly one unit, `m`, `h` or `d`; `None`
/// outside the grammar or above 2^63 − 1 seconds.
#[must_use]
pub fn fresh_seconds(fresh: &str) -> Option<i64> {
    let (digits, unit) = fresh.split_at_checked(fresh.len().checked_sub(1)?)?;
    let unit: i64 = match unit {
        "m" => 60,
        "h" => 3_600,
        "d" => 86_400,
        _ => return None,
    };
    let well_formed = !digits.is_empty()
        && !digits.starts_with('0')
        && digits.bytes().all(|byte| byte.is_ascii_digit());
    if !well_formed {
        return None;
    }
    digits.parse::<i64>().ok()?.checked_mul(unit)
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
    /// The tables a plan read: those `sources` name, each once, in the order of the manifest
    /// (RCP-2.3).
    pub fn tables_read<'a>(
        &'a self,
        sources: &BTreeSet<String>,
    ) -> impl Iterator<Item = &'a PublishedTable> + 'a {
        let named = || self.tables.iter().enumerate();
        let read: BTreeMap<usize, &PublishedTable> = sources
            .iter()
            .filter_map(|source| {
                entry_of_source(
                    named().map(|(at, table)| (table.name.as_str(), (at, table))),
                    source,
                )
            })
            .collect();
        read.into_values()
    }
}

/// The entry of `tables`, given with the `name` of its manifest table, that the relation `source`
/// of a plan or of a model names (EXD-4.1, RCP-2.3, AUD-4.5): the one way to find a table.
pub(super) fn entry_of_source<'a, T>(
    tables: impl IntoIterator<Item = (&'a str, T)>,
    source: &str,
) -> Option<T> {
    tables
        .into_iter()
        .find_map(|(name, entry)| (name == source).then_some(entry))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(name: &str, physical: &str, live: bool, token: Option<&str>) -> PublishedTable {
        PublishedTable {
            physical: physical.to_owned(),
            pin: TablePin {
                kind: PinKind::DucklakeSnapshot,
                snapshot_id: None,
                version: TableVersion::from_manifest(live, token.map(str::to_owned)),
            },
            ..PublishedTable::live(
                name.to_owned(),
                "duckdb".to_owned(),
                "/lake/a.duckdb".to_owned(),
            )
        }
    }

    #[test]
    fn rcp_2_3_a_table_read_has_a_version_only_when_not_live_and_with_a_data_token() {
        assert_eq!(table("a", "p.a", false, Some("7")).version(), Some("7"));
        assert_eq!(table("a", "p.a", true, Some("7")).version(), None);
        assert_eq!(table("a", "p.a", false, None).version(), None);
        assert!(table("a", "p.a", false, None).is_live_table());
    }

    #[test]
    fn dis_6_1a_a_target_is_read_in_the_grammar_of_mergus() {
        let target = |fresh: Option<&str>| {
            let mut table = table("a", "p.a", false, Some("7"));
            table.fresh = fresh.map(str::to_owned);
            table.target_seconds()
        };
        assert_eq!(target(Some("90m")), Some(5_400));
        assert_eq!(target(Some("6h")), Some(21_600));
        assert_eq!(target(Some("1d")), Some(86_400));
        assert_eq!(target(None), None);
        let refused = [
            "",
            "h",
            "0h",
            "06h",
            "+6h",
            "-6h",
            "6",
            "6s",
            "6 h",
            "6H",
            "1h30m",
            "6é",
            "٦h",
            "106751991167301d",
            "99999999999999999999m",
        ];
        for fresh in refused {
            assert_eq!(target(Some(fresh)), None, "{fresh}");
        }
    }

    #[test]
    fn exd_4_12_rcp_2_5_every_pin_kind_and_health_of_schema_v1_is_read_and_no_other() {
        for text in [
            "ducklake_snapshot",
            "iceberg_snapshot",
            "delta_version",
            "parquet_files",
            "connect",
            "clickhouse_table",
            "live",
        ] {
            assert!(PinKind::from_text(text).is_some(), "{text}");
        }
        assert_eq!(PinKind::from_text("snapshot"), None);
        for text in ["healthy", "stale", "degraded"] {
            assert!(TableHealth::from_text(text).is_some(), "{text}");
        }
        assert_eq!(TableHealth::from_text("unknown"), None);
    }

    #[test]
    fn rcp_2_3_the_tables_read_are_those_whose_name_is_a_source() {
        let manifest = PublicationManifest {
            published_at: Timestamp::try_from("2026-11-28T06:00:00Z".to_owned()).unwrap(),
            readable_until: UtcTimestamp::from_unix_nanoseconds(0),
            tables: vec![
                table("gold.sales", "gold.sales__4f6c20f8", false, Some("1")),
                table("gold.customers", "gold.customers", true, None),
                table("gold.areas", "gold.areas__0a1b2c3d", false, Some("2")),
            ],
        };
        let sources = BTreeSet::from(["gold.areas", "gold.sales", "other"].map(str::to_owned));
        let read: Vec<&str> = manifest
            .tables_read(&sources)
            .map(|table| table.name.as_str())
            .collect();
        assert_eq!(read, ["gold.sales", "gold.areas"]);
    }

    #[test]
    fn exd_4_1_a_source_equal_to_a_physical_finds_no_table() {
        let tables = [table(
            "gold.sales",
            "gold.sales__4f6c20f8",
            false,
            Some("1"),
        )];
        assert_eq!(
            PublishedTable::of_source(&tables, "gold.sales"),
            Some(&tables[0])
        );
        assert_eq!(
            PublishedTable::of_source(&tables, "gold.sales__4f6c20f8"),
            None
        );
        let manifest = PublicationManifest {
            published_at: Timestamp::try_from("2026-11-28T06:00:00Z".to_owned()).unwrap(),
            readable_until: UtcTimestamp::from_unix_nanoseconds(0),
            tables: tables.to_vec(),
        };
        let physical = BTreeSet::from(["gold.sales__4f6c20f8".to_owned()]);
        assert_eq!(manifest.tables_read(&physical).count(), 0);
    }

    #[test]
    fn lim_9_1a_a_relation_is_read_from_its_first_part_or_from_the_source_of_the_plan() {
        let read = |relation| PublishedTable::data_source_of(relation, "warehouse");
        assert_eq!(read("gold.sales.orders"), "gold");
        assert_eq!(read("sales.orders"), "warehouse");
        // A dot inside quotes separates nothing, and the quotes are not part of the name.
        assert_eq!(read(r#""gold"."sales"."orders""#), "gold");
        assert_eq!(read(r#""my.lake".sales.orders"#), "my.lake");
        assert_eq!(read(r#""a.b"."c""#), "warehouse");
        assert_eq!(read(r#""a""b".sales.orders"#), r#"a"b"#);
    }

    #[test]
    fn exd_4_1_a_plan_needs_the_sources_of_its_lineage_and_of_its_data_versions() {
        let needed = PublishedTable::needed_sources(["b", "a", "b"], Some(["c", "a"]));
        assert_eq!(needed, BTreeSet::from(["a", "b", "c"].map(str::to_owned)));
        let unversioned = PublishedTable::needed_sources(["a"], None::<[&str; 0]>);
        assert_eq!(unversioned, BTreeSet::from(["a".to_owned()]));
    }
}
