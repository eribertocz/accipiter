//! What a manifest states about a publication and its tables, as the request path, the
//! executors and the receipt read it (MG-REQ-0253 to MG-REQ-0259, RCP-2.3 to RCP-2.8, EXD-4).
//!
//! The session component reads the manifest from the Mergus catalog and checks it against
//! schema v1; these facts are what it found there, unchanged. They name no engine of their own:
//! `engine` and the kind of the recipe are the texts of the manifest.

use accipiter_contracts::Timestamp;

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
    /// A healthy live table that is not encrypted, named `physical`, read with `engine` from
    /// `location`: no snapshot, no version, no catalog and no freshness.
    #[must_use]
    pub const fn live(physical: String, engine: String, location: String) -> Self {
        Self {
            name: String::new(),
            physical,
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
            pin: TablePin {
                kind: PinKind::DucklakeSnapshot,
                snapshot_id: None,
                version: TableVersion::from_manifest(live, token.map(str::to_owned)),
            },
            ..PublishedTable::live(
                physical.to_owned(),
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
