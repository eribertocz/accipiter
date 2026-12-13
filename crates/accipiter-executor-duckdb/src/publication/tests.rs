//! EXD-4.1, EXD-4.7, EXD-4.9, EXD-4.12 and EXD-4.13 on publications built by hand.

use accipiter_ports::UtcTimestamp;

use super::*;

#[derive(Debug)]
struct Keys(Option<&'static str>);

impl SourceKeys for Keys {
    fn encryption_key(&self, _physical: &str) -> Option<SecretText> {
        self.0.map(|key| SecretText::new(key.to_owned()))
    }
}

fn table(physical: &str, location: &str) -> PublishedTable {
    PublishedTable {
        physical: physical.to_owned(),
        engine: "duckdb".to_owned(),
        location: location.to_owned(),
        encrypted: false,
        pin: PinKind::Live,
        snapshot_id: None,
        data_token: None,
        catalog: None,
    }
}

fn publication(tables: Vec<PublishedTable>) -> Publication {
    Publication {
        id: "4bf92f3577b34da6a3ce929d0e0e4736".to_owned(),
        readable_until: UtcTimestamp::from_unix_nanoseconds(1_000),
        tables,
    }
}

fn needed(sources: &[&str]) -> BTreeSet<String> {
    sources.iter().map(|source| (*source).to_owned()).collect()
}

fn resolve(
    publication: &Publication,
    sources: &[&str],
) -> Result<PublicationSources, ExecutionError> {
    sources_for(
        publication,
        &needed(sources),
        "conformance:sample",
        UtcTimestamp::from_unix_nanoseconds(1_000),
        &Keys(None),
    )
}

#[test]
fn exd_4_1_two_part_sources_share_the_default_database_and_three_part_ones_their_catalog() {
    let publication = publication(vec![
        table("shop.orders", "/data/default.duckdb"),
        table("shop.balances", "/data/default.duckdb"),
        table("gold.main.entries", "/data/gold.duckdb"),
        table("shop.unused", "/data/other.duckdb"),
    ]);
    let sources = resolve(
        &publication,
        &["shop.orders", "shop.balances", "gold.main.entries"],
    )
    .unwrap();
    let names: Vec<(&str, &str, bool)> = sources
        .databases
        .iter()
        .map(|database| {
            (
                database.name.as_str(),
                database.location.as_str(),
                database.default,
            )
        })
        .collect();
    assert_eq!(
        names,
        [
            ("conformance:sample", "/data/default.duckdb", true),
            ("gold", "/data/gold.duckdb", false),
        ]
    );
    assert_eq!(sources.publication, publication.id);
}

#[test]
fn exd_4_1_one_name_with_two_locations_is_not_supported() {
    let publication = publication(vec![
        table("shop.orders", "/data/a.duckdb"),
        table("shop.balances", "/data/b.duckdb"),
    ]);
    assert_eq!(
        resolve(&publication, &["shop.orders", "shop.balances"]),
        Err(ExecutionError::PinKindUnsupported)
    );
}

#[test]
fn exd_4_1_a_source_without_a_table_is_unavailable() {
    let publication = publication(vec![table("shop.orders", "/data/a.duckdb")]);
    assert_eq!(
        resolve(&publication, &["shop.missing"]),
        Err(ExecutionError::SourceUnavailable)
    );
}

#[test]
fn exd_4_9_only_live_duckdb_tables_are_read_in_0_3_0() {
    let mut parquet = table("shop.orders", "/data/orders/");
    parquet.engine = "parquet".to_owned();
    let mut pinned = table("shop.orders", "s3://lake/gold/");
    pinned.pin = PinKind::DucklakeSnapshot;
    pinned.engine = "ducklake".to_owned();
    for unreadable in [parquet, pinned] {
        let publication = publication(vec![unreadable, table("shop.other", "/data/a.duckdb")]);
        assert_eq!(
            resolve(&publication, &["shop.orders"]),
            Err(ExecutionError::PinKindUnsupported)
        );
        assert!(resolve(&publication, &["shop.other"]).is_ok());
    }
}

#[test]
fn exd_4_12_any_other_pin_is_not_supported() {
    for pin in [
        PinKind::IcebergSnapshot,
        PinKind::DeltaVersion,
        PinKind::ParquetFiles,
        PinKind::Connect,
        PinKind::OtherEngineTable,
    ] {
        let mut other = table("shop.orders", "/data/a.duckdb");
        other.pin = pin;
        let publication = publication(vec![other]);
        assert_eq!(
            resolve(&publication, &["shop.orders"]),
            Err(ExecutionError::PinKindUnsupported)
        );
    }
}

#[test]
fn exd_4_7_after_readable_until_the_version_has_expired() {
    let publication = publication(vec![table("shop.orders", "/data/a.duckdb")]);
    let at = |nanoseconds| {
        sources_for(
            &publication,
            &needed(&["shop.orders"]),
            "d",
            UtcTimestamp::from_unix_nanoseconds(nanoseconds),
            &Keys(None),
        )
    };
    assert!(at(1_000).is_ok());
    assert_eq!(at(1_001), Err(ExecutionError::VersionExpired));
}

#[test]
fn exd_4_13_an_encrypted_table_needs_its_key() {
    let mut encrypted = table("shop.orders", "/data/a.duckdb");
    encrypted.encrypted = true;
    let publication = publication(vec![encrypted]);
    let with = |keys: &Keys| {
        sources_for(
            &publication,
            &needed(&["shop.orders"]),
            "d",
            UtcTimestamp::from_unix_nanoseconds(0),
            keys,
        )
    };
    assert_eq!(with(&Keys(None)), Err(ExecutionError::SourceUnavailable));
    let sources = with(&Keys(Some("key-1"))).unwrap();
    assert_eq!(
        sources.databases[0].encryption_key,
        Some(SecretText::new("key-1".to_owned()))
    );
}

#[test]
fn exd_4_11_engine_and_location_come_from_the_manifest_and_a_local_file_needs_no_credentials() {
    let publication = publication(vec![table("shop.orders", "/data/from-the-manifest.duckdb")]);
    let sources = resolve(&publication, &["shop.orders"]).unwrap();
    assert_eq!(
        sources.databases[0].location,
        "/data/from-the-manifest.duckdb"
    );
    assert_eq!(sources.databases[0].encryption_key, None);
}

#[test]
fn exd_4_1_the_other_live_tables_are_attached_without_raising_failures() {
    let mut pinned = table("silver.main.pinned", "s3://lake/silver/");
    pinned.pin = PinKind::DucklakeSnapshot;
    let mut locked = table("bronze.main.locked", "/data/bronze.duckdb");
    locked.encrypted = true;
    let publication = publication(vec![
        table("shop.orders", "/data/default.duckdb"),
        table("shop.unused", "/data/elsewhere.duckdb"),
        table("gold.main.a", "/data/gold.duckdb"),
        table("gold.main.b", "/data/gold.duckdb"),
        table("mixed.main.a", "/data/mixed-1.duckdb"),
        table("mixed.main.b", "/data/mixed-2.duckdb"),
        pinned,
        locked,
    ]);
    let sources = resolve(&publication, &[]).unwrap();
    let attached: Vec<(&str, &str, bool, bool)> = sources
        .databases
        .iter()
        .map(|database| {
            let names = (database.name.as_str(), database.location.as_str());
            (names.0, names.1, database.default, database.required)
        })
        .collect();
    assert_eq!(attached, [("gold", "/data/gold.duckdb", false, false)]);
    let sources = resolve(&publication, &["shop.orders"]).unwrap();
    let names: Vec<(&str, &str, bool)> = sources
        .databases
        .iter()
        .map(|database| {
            (
                database.name.as_str(),
                database.location.as_str(),
                database.required,
            )
        })
        .collect();
    assert_eq!(
        names,
        [
            ("conformance:sample", "/data/default.duckdb", true),
            ("gold", "/data/gold.duckdb", false),
        ]
    );
}

#[test]
fn exd_4_1_the_default_database_is_attached_when_its_tables_share_one_location() {
    let publication = publication(vec![
        table("shop.orders", "/data/default.duckdb"),
        table("shop.balances", "/data/default.duckdb"),
    ]);
    let sources = resolve(&publication, &[]).unwrap();
    assert_eq!(sources.databases.len(), 1);
    assert!(sources.databases[0].default);
    assert!(!sources.databases[0].required);
}

fn ducklake_table(physical: &str, location: &str) -> PublishedTable {
    PublishedTable {
        physical: physical.to_owned(),
        engine: "ducklake".to_owned(),
        location: location.to_owned(),
        encrypted: false,
        pin: PinKind::DucklakeSnapshot,
        snapshot_id: Some("8".to_owned()),
        data_token: Some("8".to_owned()),
        catalog: Some(DucklakeCatalog {
            engine: "ducklake".to_owned(),
            location: location.to_owned(),
            snapshot_id: "8".to_owned(),
            data_path: Some("/lake/files/".to_owned()),
        }),
    }
}

#[test]
fn exd_4_5_each_catalog_is_attached_once_under_its_name_at_its_snapshot() {
    let publication = publication(vec![
        ducklake_table("gold.main.orders", "ducklake:/lake/gold.ducklake"),
        ducklake_table("gold.main.customers", "ducklake:/lake/gold.ducklake"),
        ducklake_table("shop.orders", "ducklake:/lake/shop.ducklake"),
    ]);
    let sources = resolve(
        &publication,
        &["gold.main.orders", "gold.main.customers", "shop.orders"],
    )
    .unwrap();
    let attached: Vec<(&str, &str, bool, Option<u64>)> = sources
        .databases
        .iter()
        .map(|database| {
            (
                database.name.as_str(),
                database.location.as_str(),
                database.default,
                database.pinned.as_ref().map(|pinned| pinned.snapshot_id),
            )
        })
        .collect();
    assert_eq!(
        attached,
        [
            (
                "conformance:sample",
                "ducklake:/lake/shop.ducklake",
                true,
                Some(8)
            ),
            ("gold", "ducklake:/lake/gold.ducklake", false, Some(8)),
        ]
    );
    assert_eq!(
        sources.databases[1].pinned.as_ref().unwrap().data_path,
        Some("/lake/files/".to_owned())
    );
}

#[test]
fn exd_2_4_a_catalog_of_another_form_fails_only_the_requests_that_need_it() {
    let mut remote = ducklake_table("silver.main.orders", "ducklake:postgres:dbname=gold");
    remote.catalog.as_mut().unwrap().data_path = None;
    let publication = publication(vec![
        remote,
        ducklake_table("gold.main.orders", "ducklake:/lake/gold.ducklake"),
    ]);
    assert_eq!(
        resolve(&publication, &["silver.main.orders"]),
        Err(ExecutionError::PinKindUnsupported)
    );
    assert!(resolve(&publication, &["gold.main.orders"]).is_ok());
}

#[test]
fn exd_4_5_a_catalog_is_never_attached_for_a_relation_the_lineage_does_not_name() {
    let publication = publication(vec![ducklake_table(
        "gold.main.orders",
        "ducklake:/lake/gold.ducklake",
    )]);
    assert_eq!(resolve(&publication, &[]).unwrap().databases, []);
}

#[test]
fn exd_4_13_an_encrypted_ducklake_table_needs_its_key_which_the_attach_does_not_carry() {
    let mut encrypted = ducklake_table("gold.main.orders", "ducklake:/lake/gold.ducklake");
    encrypted.encrypted = true;
    let publication = publication(vec![encrypted]);
    let with = |keys: &Keys| {
        sources_for(
            &publication,
            &needed(&["gold.main.orders"]),
            "d",
            UtcTimestamp::from_unix_nanoseconds(0),
            keys,
        )
    };
    assert_eq!(with(&Keys(None)), Err(ExecutionError::SourceUnavailable));
    assert_eq!(
        with(&Keys(Some("k"))).unwrap().databases[0].encryption_key,
        None
    );
}

#[test]
fn exd_3_2_the_paths_read_for_a_table() {
    let live = table("shop.orders", "/data/shop.duckdb");
    assert_eq!(live.read_paths(), ["/data/shop.duckdb"]);
    let mut pinned = ducklake_table("gold.main.orders", "ducklake:/lake/gold.ducklake");
    assert_eq!(pinned.read_paths(), ["/lake/gold.ducklake", "/lake/files/"]);
    pinned.catalog.as_mut().unwrap().data_path = None;
    assert_eq!(pinned.read_paths(), ["/lake/gold.ducklake"]);
}

#[test]
fn exd_2_4_the_paths_read_for_a_table_of_a_sqlite_catalog() {
    let pinned = ducklake_table("gold.main.orders", "ducklake:sqlite:/lake/gold.sqlite");
    assert_eq!(pinned.read_paths(), ["/lake/gold.sqlite", "/lake/files/"]);
}
