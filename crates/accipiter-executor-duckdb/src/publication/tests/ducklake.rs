//! The names and the catalogs of `DuckLake` tables (EXD-4.1b, EXD-4.5), on publications built by
//! hand.

use super::*;

/// A `DuckLake` table named `name`, stored as Mergus stores it.
pub(super) fn ducklake_table(name: &str, location: &str) -> PublishedTable {
    PublishedTable {
        physical: format!("{name}__0a1b2c3d"),
        pin: TablePin {
            kind: PinKind::DucklakeSnapshot,
            snapshot_id: Some("8".to_owned()),
            version: TableVersion::DataToken("8".to_owned()),
        },
        catalog: Some(PublishedCatalog {
            engine: "ducklake".to_owned(),
            location: location.to_owned(),
            snapshot_id: "8".to_owned(),
            data_path: Some("/lake/files/".to_owned()),
        }),
        ..PublishedTable::live(name.to_owned(), "ducklake".to_owned(), location.to_owned())
    }
}

#[test]
fn exd_4_5_each_catalog_is_attached_once_at_its_snapshot_whatever_the_names_over_it() {
    let publication = publication(vec![
        ducklake_table("gold.main.orders", "ducklake:/lake/gold.ducklake"),
        ducklake_table("silver.main.customers", "ducklake:/lake/gold.ducklake"),
        ducklake_table("shop.orders", "ducklake:/lake/shop.ducklake"),
    ]);
    let sources = resolve_listed(
        &publication,
        &["gold.main.orders", "silver.main.customers", "shop.orders"],
    )
    .unwrap();
    assert_eq!(sources.databases, []);
    let [gold, shop] = sources.catalogs.as_slice() else {
        panic!("two catalogs: {sources:?}");
    };
    assert_eq!(gold.location, "ducklake:/lake/gold.ducklake");
    assert_eq!(shop.location, "ducklake:/lake/shop.ducklake");
    for catalog in [gold, shop] {
        assert_eq!(catalog.pinned.snapshot_id, 8);
        assert_eq!(catalog.pinned.data_path.as_deref(), Some("/lake/files/"));
    }
    assert_eq!(
        names(gold),
        [
            (
                "gold/main/orders".to_owned(),
                "gold.main.orders__0a1b2c3d",
                true
            ),
            (
                "silver/main/customers".to_owned(),
                "silver.main.customers__0a1b2c3d",
                true
            ),
        ]
    );
    assert_eq!(
        names(shop),
        [(
            "conformance:sample/shop/orders".to_owned(),
            "shop.orders__0a1b2c3d",
            true
        )]
    );
    assert_eq!(
        sources.default_database.as_deref(),
        Some("conformance:sample")
    );
}

#[test]
fn exd_4_1b_the_other_tables_of_the_catalog_are_named_only_when_the_plan_lists_no_version() {
    let publication = publication(vec![
        ducklake_table("gold.main.orders", "ducklake:/lake/gold.ducklake"),
        ducklake_table("gold.main.visits", "ducklake:/lake/gold.ducklake"),
        ducklake_table("gold.main.other", "ducklake:/lake/other.ducklake"),
        table("bronze.main.raw", "/data/bronze.duckdb"),
    ]);
    let listed = resolve_listed(&publication, &["gold.main.orders"]).unwrap();
    let needed = (
        "gold/main/orders".to_owned(),
        "gold.main.orders__0a1b2c3d",
        true,
    );
    assert_eq!(names(&listed.catalogs[0]), std::slice::from_ref(&needed));
    assert_eq!(listed.databases, [], "every relation is listed");
    let unlisted = resolve(&publication, &["gold.main.orders"]).unwrap();
    assert_eq!(unlisted.catalogs.len(), 1);
    let other = (
        "gold/main/visits".to_owned(),
        "gold.main.visits__0a1b2c3d",
        false,
    );
    assert_eq!(names(&unlisted.catalogs[0]), [needed, other]);
    assert_eq!(unlisted.databases.len(), 1);
}

#[test]
fn exd_4_1_a_source_equal_to_a_physical_names_no_table() {
    let publication = publication(vec![ducklake_table(
        "gold.main.orders",
        "ducklake:/lake/gold.ducklake",
    )]);
    assert_eq!(
        resolve(&publication, &["gold.main.orders__0a1b2c3d"]),
        Err(ExecutionError::SourceUnavailable)
    );
}

#[test]
fn exd_4_1a_a_live_table_whose_physical_is_not_its_name_is_not_supported() {
    let mut renamed = table("shop.orders", "/data/shop.duckdb");
    renamed.physical = "shop.orders__0a1b2c3d".to_owned();
    let publication = publication(vec![renamed]);
    assert_eq!(
        resolve(&publication, &["shop.orders"]),
        Err(ExecutionError::PinKindUnsupported)
    );
    assert_eq!(resolve(&publication, &[]).unwrap().databases, []);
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
fn exd_4_5_a_catalog_is_never_attached_for_a_relation_the_plan_does_not_name() {
    let publication = publication(vec![ducklake_table(
        "gold.main.orders",
        "ducklake:/lake/gold.ducklake",
    )]);
    let sources = resolve(&publication, &[]).unwrap();
    assert_eq!((sources.databases, sources.catalogs), (vec![], vec![]));
}

#[test]
fn exd_4_13_an_encrypted_ducklake_table_needs_its_key_which_the_attach_does_not_carry() {
    let mut encrypted = ducklake_table("gold.main.orders", "ducklake:/lake/gold.ducklake");
    encrypted.encrypted = true;
    let publication = publication(vec![encrypted]);
    let with = |keys: &Keys| sources_at(&publication, &["gold.main.orders"], 0, keys);
    assert_eq!(with(&Keys(None)), Err(ExecutionError::SourceUnavailable));
    let sources = serde_json::to_string(&with(&Keys(Some("k-7d1e"))).unwrap()).unwrap();
    assert!(!sources.contains("k-7d1e"), "{sources}");
}
