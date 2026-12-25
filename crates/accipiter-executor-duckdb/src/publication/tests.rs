//! EXD-4.1, EXD-4.7, EXD-4.9, EXD-4.12 and EXD-4.13 on publications built by hand.

use std::collections::BTreeSet;

use accipiter_ports::{PublishedCatalog, TablePin, TableVersion, UtcTimestamp};

use super::*;
use crate::failure::ExecutionError;

mod ducklake;

use ducklake::ducklake_table;

#[derive(Debug)]
struct Keys(Option<&'static str>);

impl SourceKeys for Keys {
    fn encryption_key(&self, _physical: &str) -> Option<SecretText> {
        self.0.map(|key| SecretText::new(key.to_owned()))
    }
}

fn table(name: &str, location: &str) -> PublishedTable {
    PublishedTable::live(name.to_owned(), "duckdb".to_owned(), location.to_owned())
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

/// What a request that needs `sources` reads, whose plan is tied to no version, at `now`.
fn sources_at(
    publication: &Publication,
    sources: &[&str],
    now: i128,
    keys: &Keys,
) -> Result<PublicationSources, ExecutionError> {
    let needed = NeededTables {
        sources: &needed(sources),
        all_listed: false,
        data_source: "conformance:sample",
    };
    let now = UtcTimestamp::from_unix_nanoseconds(now);
    sources_for(publication, &needed, now, keys)
}

fn resolve(
    publication: &Publication,
    sources: &[&str],
) -> Result<PublicationSources, ExecutionError> {
    sources_at(publication, sources, 1_000, &Keys(None))
}

/// What a request that needs `sources` reads, whose plan lists every relation it scans.
fn resolve_listed(
    publication: &Publication,
    sources: &[&str],
) -> Result<PublicationSources, ExecutionError> {
    let needed = NeededTables {
        sources: &needed(sources),
        all_listed: true,
        data_source: "conformance:sample",
    };
    let now = UtcTimestamp::from_unix_nanoseconds(1_000);
    sources_for(publication, &needed, now, &Keys(None))
}

/// The names given in `catalog`: the relation, its table and whether it is needed.
fn names(catalog: &AttachedCatalog) -> Vec<(String, &str, bool)> {
    catalog
        .relations
        .iter()
        .map(|relation| {
            let source = [&relation.database, &relation.schema, &relation.name];
            (
                source.map(String::as_str).join("/"),
                relation.physical.as_str(),
                relation.required,
            )
        })
        .collect()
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
    let names: Vec<(&str, &str)> = sources
        .databases
        .iter()
        .map(|database| (database.name.as_str(), database.location.as_str()))
        .collect();
    assert_eq!(
        names,
        [
            ("conformance:sample", "/data/default.duckdb"),
            ("gold", "/data/gold.duckdb"),
        ]
    );
    assert_eq!(
        sources.default_database.as_deref(),
        Some("conformance:sample")
    );
    assert_eq!(sources.publication, publication.id);
}

/// The database, the schema and the table that `source` names, or the failure of a request that
/// needs it.
fn named(source: &str) -> Result<[String; 3], ExecutionError> {
    let publication = publication(vec![ducklake_table(source, "ducklake:/lake/gold.ducklake")]);
    let mut sources = resolve_listed(&publication, &[source])?;
    let relation = sources.catalogs.remove(0).relations.remove(0);
    Ok([relation.database, relation.schema, relation.name])
}

#[test]
fn exd_4_1_a_dot_between_quotes_separates_nothing_and_the_quotes_are_not_of_the_name() {
    for (source, parts) in [
        (r#""main"."a.b""#, ["conformance:sample", "main", "a.b"]),
        (r#""a"."b"."c""#, ["a", "b", "c"]),
        (r#"gold."it""s.""x"""."c""#, ["gold", r#"it"s."x""#, "c"]),
        (r#"go"ld.sales.orders"#, [r#"go"ld"#, "sales", "orders"]),
    ] {
        assert_eq!(named(source), Ok(parts.map(str::to_owned)), "{source}");
    }
}

#[test]
fn exd_4_1_a_source_that_is_no_name_of_two_or_three_parts_is_unavailable() {
    for source in [
        "orders",
        r#""main.orders""#,
        "a.b.c.d",
        "main.",
        r#"main."""#,
        r#"main."orders"#,
        r#"main."orders"x"#,
    ] {
        assert_eq!(
            named(source),
            Err(ExecutionError::SourceUnavailable),
            "{source}"
        );
    }
}

#[test]
fn exd_4_1_a_live_file_has_the_name_without_its_quotes() {
    let publication = publication(vec![
        table(r#""a"."b"."c""#, "/data/a.duckdb"),
        table(r#""main"."a.b""#, "/data/default.duckdb"),
    ]);
    let sources = resolve(&publication, &[r#""a"."b"."c""#, r#""main"."a.b""#]).unwrap();
    let names: Vec<&str> = sources
        .databases
        .iter()
        .map(|database| database.name.as_str())
        .collect();
    assert_eq!(names, ["a", "conformance:sample"]);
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
    pinned.pin.kind = PinKind::DucklakeSnapshot;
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
        other.pin.kind = pin;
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
    let at = |nanoseconds| sources_at(&publication, &["shop.orders"], nanoseconds, &Keys(None));
    assert!(at(1_000).is_ok());
    assert_eq!(at(1_001), Err(ExecutionError::VersionExpired));
}

#[test]
fn exd_4_13_an_encrypted_table_needs_its_key() {
    let mut encrypted = table("shop.orders", "/data/a.duckdb");
    encrypted.encrypted = true;
    let publication = publication(vec![encrypted]);
    let with = |keys: &Keys| sources_at(&publication, &["shop.orders"], 0, keys);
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
fn exd_4_1a_the_other_live_tables_are_attached_without_raising_failures() {
    let mut pinned = table("silver.main.pinned", "s3://lake/silver/");
    pinned.pin.kind = PinKind::DucklakeSnapshot;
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
    let attached: Vec<(&str, &str, bool)> = sources
        .databases
        .iter()
        .map(|database| {
            let names = (database.name.as_str(), database.location.as_str());
            (names.0, names.1, database.required)
        })
        .collect();
    assert_eq!(attached, [("gold", "/data/gold.duckdb", false)]);
    assert_eq!(sources.default_database, None);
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
    assert_eq!(
        sources.default_database.as_deref(),
        Some("conformance:sample")
    );
    assert!(!sources.databases[0].required);
}

#[test]
fn exd_3_2_the_paths_read_for_a_table() {
    let live = table("shop.orders", "/data/shop.duckdb");
    assert_eq!(read_paths(&live), ["/data/shop.duckdb"]);
    let mut pinned = ducklake_table("gold.main.orders", "ducklake:/lake/gold.ducklake");
    assert_eq!(read_paths(&pinned), ["/lake/gold.ducklake", "/lake/files/"]);
    pinned.catalog.as_mut().unwrap().data_path = None;
    assert_eq!(read_paths(&pinned), ["/lake/gold.ducklake"]);
}

#[test]
fn exd_2_4_the_paths_read_for_a_table_of_a_sqlite_catalog() {
    let pinned = ducklake_table("gold.main.orders", "ducklake:sqlite:/lake/gold.sqlite");
    assert_eq!(read_paths(&pinned), ["/lake/gold.sqlite", "/lake/files/"]);
}
