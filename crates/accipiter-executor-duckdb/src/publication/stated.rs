//! A publication as its manifest states it, read for one request: the executor reads the
//! publication the request pinned, whichever adopted publication it is (EXD-4.8, PRI-8).

use std::collections::BTreeSet;
use std::path::Path;

use accipiter_ports::PublicationManifest;

use super::{Publication, read_paths};

impl Publication {
    /// The publication of the manifest `id`, as `manifest` states it: its tables are those the
    /// session component read, their pin and version parsed there once. A catalog keeps the
    /// `data_path` its manifest gives; without one, the data path of its metadata applies
    /// (EXD-4.5).
    #[must_use]
    pub fn from_manifest(id: &str, manifest: &PublicationManifest) -> Self {
        Self {
            id: id.to_owned(),
            readable_until: manifest.readable_until,
            tables: manifest.tables.clone(),
        }
    }

    /// What a worker process may read for this publication (EXD-3.2): for each path a table is
    /// read from, a remote prefix as it is, and a local path, which names the file of a
    /// `DuckDB` table or the metadata file of a `DuckLake` catalog, through the directory that
    /// holds it.
    #[must_use]
    pub fn readable_locations(&self) -> BTreeSet<String> {
        self.tables
            .iter()
            .flat_map(read_paths)
            .map(readable_location)
            .collect()
    }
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
    use accipiter_ports::{
        PinKind, PublishedCatalog, PublishedTable, TablePin, TableVersion, UtcTimestamp,
    };

    use super::*;

    fn stated(kind: PinKind, location: &str, catalog: Option<PublishedCatalog>) -> PublishedTable {
        PublishedTable {
            name: "orders".to_owned(),
            pin: TablePin {
                kind,
                snapshot_id: Some("5".to_owned()),
                version: TableVersion::DataToken("3".to_owned()),
            },
            catalog,
            ..PublishedTable::live(
                "gold.main.orders".to_owned(),
                "ducklake".to_owned(),
                location.to_owned(),
            )
        }
    }

    fn manifest(tables: Vec<PublishedTable>) -> PublicationManifest {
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
            PinKind::DucklakeSnapshot,
            "ducklake:/lake/a.ducklake",
            Some(catalog),
        )]);
        let publication = Publication::from_manifest("m-1", &manifest);
        assert_eq!(publication.id, "m-1");
        assert_eq!(
            publication.readable_until,
            UtcTimestamp::from_unix_nanoseconds(9)
        );
        assert_eq!(publication.tables, manifest.tables);
        let table = &publication.tables[0];
        assert_eq!(table.pin.kind, PinKind::DucklakeSnapshot);
        assert_eq!(table.version(), Some("3"));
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
            PinKind::DucklakeSnapshot,
            "ducklake:sqlite:/lake/a.sqlite",
            Some(catalog),
        )]);
        let publication = Publication::from_manifest("m-1", &manifest);
        let read = publication.tables[0].catalog.as_ref().unwrap();
        assert_eq!(read.data_path.as_deref(), Some("s3://lake/gold/"));
    }

    #[test]
    fn exd_3_2_a_remote_prefix_is_readable_as_it_is() {
        let live = stated(PinKind::Live, "s3://bucket/prefix/a.duckdb", None);
        let publication = Publication::from_manifest("m-1", &manifest(vec![live]));
        assert_eq!(
            publication.readable_locations(),
            BTreeSet::from(["s3://bucket/prefix/a.duckdb".to_owned()])
        );
    }
}
