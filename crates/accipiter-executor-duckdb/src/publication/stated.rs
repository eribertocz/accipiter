//! A publication as its manifest states it, read for one request: the executor reads the
//! publication the request pinned, whichever adopted publication it is (EXD-4.8, PRI-8).

use std::collections::BTreeSet;
use std::path::Path;

use accipiter_ports::{PublicationManifest, PublishedTable as StatedTable};

use super::{DucklakeCatalog, PinKind, Publication, PublishedTable};

impl PinKind {
    /// The kind whose `pin.kind` is `text` (MG-REQ-0253.2), or `None` for a text schema v1 does
    /// not allow.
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

impl Publication {
    /// The publication of the manifest `id`, as `manifest` states it; `None` when a table has a
    /// kind of recipe schema v1 does not allow. A catalog keeps the `data_path` its manifest
    /// gives; without one, the data path of its metadata applies (EXD-4.5).
    #[must_use]
    pub fn from_manifest(id: &str, manifest: &PublicationManifest) -> Option<Self> {
        Some(Self {
            id: id.to_owned(),
            readable_until: manifest.readable_until,
            tables: manifest
                .tables
                .iter()
                .map(published_table)
                .collect::<Option<_>>()?,
        })
    }

    /// What a worker process may read for this publication (EXD-3.2): for each path a table is
    /// read from, a remote prefix as it is, and a local path, which names the file of a
    /// `DuckDB` table or the metadata file of a `DuckLake` catalog, through the directory that
    /// holds it.
    #[must_use]
    pub fn readable_locations(&self) -> BTreeSet<String> {
        self.tables
            .iter()
            .flat_map(PublishedTable::read_paths)
            .map(readable_location)
            .collect()
    }
}

/// The table `table` of a manifest, as the executor reads it.
fn published_table(table: &StatedTable) -> Option<PublishedTable> {
    Some(PublishedTable {
        physical: table.physical.clone(),
        engine: table.engine.clone(),
        location: table.location.clone(),
        encrypted: table.encrypted,
        pin: PinKind::from_text(&table.pin_kind)?,
        snapshot_id: table.snapshot_id.clone(),
        data_token: table.data_token.clone(),
        catalog: table.catalog.as_ref().map(|catalog| DucklakeCatalog {
            engine: catalog.engine.clone(),
            location: catalog.location.clone(),
            snapshot_id: catalog.snapshot_id.clone(),
            data_path: catalog.data_path.clone(),
        }),
    })
}

/// What a worker process may read for `location` (EXD-3.2).
fn readable_location(location: &str) -> String {
    if location.contains("://") {
        return location.to_owned();
    }
    Path::new(location).parent().map_or_else(
        || location.to_owned(),
        |parent| parent.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use accipiter_contracts::Timestamp;
    use accipiter_ports::{PublishedCatalog, UtcTimestamp};

    use super::*;

    fn stated(pin_kind: &str, location: &str, catalog: Option<PublishedCatalog>) -> StatedTable {
        StatedTable {
            name: "orders".to_owned(),
            physical: "gold.main.orders".to_owned(),
            engine: "ducklake".to_owned(),
            location: location.to_owned(),
            encrypted: false,
            pin_kind: pin_kind.to_owned(),
            snapshot_id: Some("5".to_owned()),
            data_token: Some("3".to_owned()),
            live: false,
            catalog,
            data_as_of: None,
            fresh: None,
            health: "healthy".to_owned(),
        }
    }

    fn manifest(tables: Vec<StatedTable>) -> PublicationManifest {
        PublicationManifest {
            published_at: Timestamp::try_from("2026-11-28T06:00:00Z".to_owned()).unwrap(),
            readable_until: UtcTimestamp::from_unix_nanoseconds(9),
            tables,
        }
    }

    #[test]
    fn exd_4_8_the_publication_of_a_request_is_read_from_its_manifest() {
        let catalog = PublishedCatalog {
            engine: "ducklake".to_owned(),
            location: "ducklake:/lake/a.ducklake".to_owned(),
            snapshot_id: "5".to_owned(),
            data_path: None,
        };
        let manifest = manifest(vec![stated(
            "ducklake_snapshot",
            "ducklake:/lake/a.ducklake",
            Some(catalog),
        )]);
        let publication = Publication::from_manifest("m-1", &manifest).unwrap();
        assert_eq!(publication.id, "m-1");
        assert_eq!(
            publication.readable_until,
            UtcTimestamp::from_unix_nanoseconds(9)
        );
        let table = &publication.tables[0];
        assert_eq!(table.pin, PinKind::DucklakeSnapshot);
        assert_eq!(table.data_token.as_deref(), Some("3"));
        let read = table.catalog.as_ref().unwrap();
        assert_eq!(read.snapshot_id, "5");
        assert_eq!(read.data_path, None);
        assert_eq!(
            publication.readable_locations(),
            BTreeSet::from(["/lake".to_owned()])
        );
    }

    #[test]
    fn exd_4_5_the_data_path_of_a_manifest_catalog_is_read() {
        let catalog = PublishedCatalog {
            engine: "ducklake".to_owned(),
            location: "ducklake:sqlite:/lake/a.sqlite".to_owned(),
            snapshot_id: "5".to_owned(),
            data_path: Some("s3://lake/gold/".to_owned()),
        };
        let manifest = manifest(vec![stated(
            "ducklake_snapshot",
            "ducklake:sqlite:/lake/a.sqlite",
            Some(catalog),
        )]);
        let publication = Publication::from_manifest("m-1", &manifest).unwrap();
        let read = publication.tables[0].catalog.as_ref().unwrap();
        assert_eq!(read.data_path.as_deref(), Some("s3://lake/gold/"));
    }

    #[test]
    fn exd_3_2_a_remote_prefix_is_readable_as_it_is() {
        let live = stated("live", "s3://bucket/prefix/a.duckdb", None);
        let publication = Publication::from_manifest("m-1", &manifest(vec![live])).unwrap();
        assert_eq!(
            publication.readable_locations(),
            BTreeSet::from(["s3://bucket/prefix/a.duckdb".to_owned()])
        );
    }

    #[test]
    fn exd_4_8_every_kind_of_schema_v1_is_read_and_no_other() {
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
        let unknown = manifest(vec![stated("other", "/x/a.duckdb", None)]);
        assert_eq!(Publication::from_manifest("m-1", &unknown), None);
    }
}
