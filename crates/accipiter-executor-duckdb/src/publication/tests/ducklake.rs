//! The catalogs of `DuckLake` tables (EXD-4.5), on publications built by hand.

use accipiter_ports::{PublishedCatalog, TablePin, TableVersion};

use super::*;

pub(super) fn ducklake_table(physical: &str, location: &str) -> PublishedTable {
    PublishedTable {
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
        ..PublishedTable::live(
            physical.to_owned(),
            "ducklake".to_owned(),
            location.to_owned(),
        )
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
