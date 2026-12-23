//! EXD-2.4, EXD-4.5 and EXD-4.6 on tables and plans built by hand.

use accipiter_ports::{PublishedCatalog, TablePin, TableVersion, UtcTimestamp};

use super::*;

fn catalog(location: &str, snapshot_id: &str, data_path: Option<&str>) -> PublishedCatalog {
    PublishedCatalog {
        engine: "ducklake".to_owned(),
        location: location.to_owned(),
        snapshot_id: snapshot_id.to_owned(),
        data_path: data_path.map(str::to_owned),
    }
}

fn table(name: &str, catalog: PublishedCatalog) -> PublishedTable {
    let location = catalog.location.clone();
    PublishedTable {
        physical: format!("{name}__0a1b2c3d"),
        pin: TablePin {
            kind: PinKind::DucklakeSnapshot,
            snapshot_id: Some(catalog.snapshot_id.clone()),
            version: TableVersion::DataToken("3".to_owned()),
        },
        catalog: Some(catalog),
        ..PublishedTable::live(name.to_owned(), "ducklake".to_owned(), location)
    }
}

fn version(source: &str, version: &str) -> DataVersion {
    DataVersion {
        source: source.to_owned(),
        period: "*".to_owned(),
        version: crate::plan::VersionToken {
            origin: "ducklake:test".to_owned(),
            snapshot: version.to_owned(),
        },
    }
}

#[test]
fn exd_2_4_a_local_file_catalog_with_local_or_absent_data_is_read() {
    for location in [
        "ducklake:/lake/gold.ducklake",
        "ducklake:sqlite:/lake/gold.sqlite",
    ] {
        for data_path in [None, Some("/lake/files/"), Some("relative/files")] {
            let table = table("gold.main.orders", catalog(location, "12", data_path));
            assert_eq!(
                pinned_snapshot(&table),
                Ok(PinnedSnapshot {
                    snapshot_id: 12,
                    data_path: data_path.map(str::to_owned),
                }),
                "{location} {data_path:?}"
            );
        }
    }
}

#[test]
fn exd_2_4_the_metadata_file_of_each_form_is_named_with_its_format() {
    assert_eq!(
        metadata_file("ducklake:/lake/gold.ducklake"),
        Some(("/lake/gold.ducklake", MetadataFormat::DuckDb))
    );
    assert_eq!(
        metadata_file("ducklake:sqlite:/lake/gold.sqlite"),
        Some(("/lake/gold.sqlite", MetadataFormat::Sqlite))
    );
    assert_eq!(metadata_file("/lake/gold.ducklake"), None);
}

#[test]
fn exd_2_4_other_catalog_forms_are_not_supported() {
    for (location, data_path) in [
        ("ducklake:postgres:dbname=lake host=localhost", None),
        ("ducklake:postgres:dbname=gold", None),
        ("ducklake:s3://bucket/gold.ducklake", None),
        ("ducklake:sqlite:s3://bucket/gold.sqlite", None),
        ("ducklake:/lake/gold.ducklake", Some("s3://bucket/files/")),
        (
            "ducklake:sqlite:/lake/gold.sqlite",
            Some("s3://bucket/files/"),
        ),
        ("ducklake:", None),
        ("ducklake:sqlite:", None),
        ("/lake/gold.ducklake", None),
    ] {
        let table = table("gold.main.orders", catalog(location, "12", data_path));
        assert_eq!(
            pinned_snapshot(&table),
            Err(ExecutionError::PinKindUnsupported),
            "{location} {data_path:?}"
        );
    }
}

#[test]
fn exd_4_5_a_snapshot_id_that_is_not_a_decimal_integer_is_not_attached() {
    for snapshot_id in [
        "",
        "-1",
        "+1",
        "1.0",
        "0x10",
        " 1",
        "99999999999999999999999",
    ] {
        let table = table(
            "gold.main.orders",
            catalog("ducklake:/lake/gold.ducklake", snapshot_id, None),
        );
        assert_eq!(
            pinned_snapshot(&table),
            Err(ExecutionError::PinKindUnsupported),
            "{snapshot_id:?}"
        );
    }
}

#[test]
fn exd_4_5_a_table_whose_location_differs_from_its_catalog_is_not_supported() {
    let mut moved = table(
        "gold.main.orders",
        catalog("ducklake:/lake/gold.ducklake", "12", None),
    );
    moved.location = "ducklake:/lake/other.ducklake".to_owned();
    assert_eq!(
        pinned_snapshot(&moved),
        Err(ExecutionError::PinKindUnsupported)
    );
    let mut without = moved.clone();
    without.catalog = None;
    assert_eq!(
        pinned_snapshot(&without),
        Err(ExecutionError::PinKindUnsupported)
    );
    let mut other_engine = table(
        "gold.main.orders",
        catalog("ducklake:/lake/gold.ducklake", "12", None),
    );
    if let Some(catalog) = other_engine.catalog.as_mut() {
        catalog.engine = "iceberg".to_owned();
    }
    assert_eq!(
        pinned_snapshot(&other_engine),
        Err(ExecutionError::PinKindUnsupported)
    );
}

fn publication(tables: Vec<PublishedTable>) -> Publication {
    Publication {
        id: "m".to_owned(),
        readable_until: UtcTimestamp::from_unix_nanoseconds(0),
        tables,
    }
}

fn needed(sources: &[&str]) -> BTreeSet<String> {
    sources.iter().map(|source| (*source).to_owned()).collect()
}

#[test]
fn exd_4_6_the_versions_of_the_plan_and_the_snapshot_of_the_pin_hold() {
    let publication = publication(vec![table(
        "gold.main.orders",
        catalog("ducklake:/lake/gold.ducklake", "12", None),
    )]);
    let sources = needed(&["gold.main.orders"]);
    let versions = [version("gold.main.orders", "3")];
    assert_eq!(
        check_versions(&publication, &sources, Some(&versions)),
        Ok(())
    );
    assert_eq!(check_versions(&publication, &sources, None), Ok(()));
    assert_eq!(check_versions(&publication, &sources, Some(&[])), Ok(()));
}

#[test]
fn exd_4_6_a_version_that_is_not_the_data_token_is_rexe_04() {
    let publication = publication(vec![table(
        "gold.main.orders",
        catalog("ducklake:/lake/gold.ducklake", "12", None),
    )]);
    let sources = needed(&["gold.main.orders"]);
    let versions = [version("gold.main.orders", "4")];
    assert_eq!(
        check_versions(&publication, &sources, Some(&versions)),
        Err(ExecutionError::VersionMismatch)
    );
    let mut tokenless = publication.clone();
    tokenless.tables[0].pin.version = TableVersion::Live;
    let versions = [version("gold.main.orders", "3")];
    assert_eq!(
        check_versions(&tokenless, &sources, Some(&versions)),
        Err(ExecutionError::VersionMismatch)
    );
}

#[test]
fn exd_4_6_a_pin_that_is_not_the_snapshot_of_its_catalog_is_rexe_04() {
    let mut pinned = table(
        "gold.main.orders",
        catalog("ducklake:/lake/gold.ducklake", "12", None),
    );
    for snapshot_id in [Some("11"), None] {
        pinned.pin.snapshot_id = snapshot_id.map(str::to_owned);
        let publication = publication(vec![pinned.clone()]);
        assert_eq!(
            check_versions(&publication, &needed(&["gold.main.orders"]), None),
            Err(ExecutionError::VersionMismatch),
            "{snapshot_id:?}"
        );
    }
}

#[test]
fn exd_4_6_live_tables_are_not_checked() {
    let mut live = table(
        "shop.orders",
        catalog("ducklake:/lake/gold.ducklake", "12", None),
    );
    live.pin = TablePin::live();
    live.engine = "duckdb".to_owned();
    let publication = publication(vec![live]);
    let versions = [version("shop.orders", "7"), version("shop.unknown", "1")];
    assert_eq!(
        check_versions(&publication, &needed(&["shop.orders"]), Some(&versions)),
        Ok(())
    );
}

#[test]
fn exd_4_6_a_pinned_table_without_a_data_token_has_no_version_to_match() {
    let mut problem = table(
        "gold.main.orders",
        catalog("ducklake:/lake/gold.ducklake", "12", None),
    );
    problem.pin.version = TableVersion::from_manifest(false, None);
    assert_eq!(problem.pin.kind, PinKind::DucklakeSnapshot);
    assert!(problem.is_live_table());
    let pinned = publication(vec![problem]);
    let sources = needed(&["gold.main.orders"]);
    assert_eq!(check_versions(&pinned, &sources, None), Ok(()));
    assert_eq!(
        check_versions(&pinned, &sources, Some(&[version("gold.main.orders", "3")])),
        Err(ExecutionError::VersionMismatch)
    );
    let mut marked_live = table(
        "gold.main.orders",
        catalog("ducklake:/lake/gold.ducklake", "12", None),
    );
    marked_live.pin.version = TableVersion::from_manifest(true, Some("3".to_owned()));
    assert!(marked_live.is_live_table());
    assert_eq!(
        check_versions(
            &publication(vec![marked_live]),
            &sources,
            Some(&[version("gold.main.orders", "3")])
        ),
        Err(ExecutionError::VersionMismatch)
    );
}

/// The version `snapshot` of the period `period` of `source`.
fn period(source: &str, period: &str, snapshot: &str) -> DataVersion {
    DataVersion {
        period: period.to_owned(),
        ..version(source, snapshot)
    }
}

#[test]
fn exd_4_6_the_periods_of_a_table_have_versions_of_their_own_up_to_the_snapshot() {
    let publication = publication(vec![table(
        "gold.main.orders",
        catalog("ducklake:/lake/gold.ducklake", "12", None),
    )]);
    let sources = needed(&["gold.main.orders"]);
    let check = |snapshots: &[&str]| {
        let versions: Vec<DataVersion> = snapshots
            .iter()
            .map(|snapshot| period("gold.main.orders", "2026-11-01", snapshot))
            .collect();
        check_versions(&publication, &sources, Some(&versions))
    };
    assert_eq!(check(&["1", "3", "12"]), Ok(()));
    for wrong in ["13", "", "-1", "1.0", "orders-1", "99999999999999999999999"] {
        assert_eq!(
            check(&["3", wrong]),
            Err(ExecutionError::VersionMismatch),
            "{wrong:?}"
        );
    }
}
