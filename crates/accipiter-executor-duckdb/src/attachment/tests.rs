//! The statements that create the names of EXD-4.1b.

use std::path::Path;

use super::*;
use crate::embedded::DUCKLAKE;
use crate::engine::literal;
use crate::publication::{AttachedCatalog, PinnedSnapshot};

/// The relation `database.schema.name` over the table `physical`.
fn relation(database: &str, schema: &str, name: &str, physical: &str) -> NamedRelation {
    NamedRelation {
        database: database.to_owned(),
        schema: schema.to_owned(),
        name: name.to_owned(),
        physical: physical.to_owned(),
        required: true,
    }
}

#[test]
fn exd_4_1b_a_name_is_a_view_over_the_physical_table_and_nothing_else() {
    let orders = relation("gold", "sales", "orders", "gold.sales.orders__4f6c20f8");
    assert_eq!(database_statement(&orders), "ATTACH ':memory:' AS \"gold\"");
    assert_eq!(
        schema_statement(&orders),
        "CREATE SCHEMA IF NOT EXISTS \"gold\".\"sales\""
    );
    assert_eq!(
        view_statement(&orders, &catalog_name(0)),
        "CREATE VIEW \"gold\".\"sales\".\"orders\" AS SELECT * FROM \
         \"accipiter.catalog.0\".\"main\".\"gold.sales.orders__4f6c20f8\""
    );
}

#[test]
fn exd_4_1b_a_quote_in_a_physical_or_a_part_of_a_source_stays_an_identifier() {
    let quoted = relation("g\"o'ld", "s\"a'les", "o\"r'ders", "p\"; DROP VIEW x; --'");
    assert_eq!(
        database_statement(&quoted),
        "ATTACH ':memory:' AS \"g\"\"o'ld\""
    );
    assert_eq!(
        schema_statement(&quoted),
        "CREATE SCHEMA IF NOT EXISTS \"g\"\"o'ld\".\"s\"\"a'les\""
    );
    assert_eq!(
        view_statement(&quoted, &catalog_name(1)),
        "CREATE VIEW \"g\"\"o'ld\".\"s\"\"a'les\".\"o\"\"r'ders\" AS SELECT * FROM \
         \"accipiter.catalog.1\".\"main\".\"p\"\"; DROP VIEW x; --'\""
    );
}

#[test]
fn exd_4_1b_the_name_of_a_catalog_is_no_part_of_a_source() {
    assert!(catalog_name(0).contains('.'));
}

/// The plan the engine ran for `sql`, with what each scan read.
fn analyzed(connection: &Connection, sql: &str) -> String {
    connection
        .query_row(&format!("EXPLAIN ANALYZE {sql}"), [], |row| row.get(1))
        .unwrap()
}

/// Writes a `DuckLake` catalog under `root` whose table `physical` holds ten orders of each of
/// five days, partitioned by day, and returns its metadata file and its data directory.
fn partitioned(connection: &Connection, root: &Path, physical: &str) -> (String, String) {
    let text = |name: &str| root.join(name).to_string_lossy().into_owned();
    let (metadata, data) = (text("gold.ducklake"), text("data"));
    let table = identifier(physical);
    let script = format!(
        "ATTACH {} AS lake (DATA_PATH {}); \
         CREATE TABLE lake.{table} (placed_on DATE, amount INTEGER); \
         ALTER TABLE lake.{table} SET PARTITIONED BY (placed_on); \
         INSERT INTO lake.{table} SELECT DATE '2026-10-01' + CAST(i % 5 AS INTEGER), i \
         FROM range(50) AS r(i); DETACH lake;",
        literal(&format!("ducklake:{metadata}")),
        literal(&data)
    );
    connection.execute_batch(&script).unwrap();
    (metadata, data)
}

#[test]
fn exd_4_1b_a_filter_on_the_partition_reads_only_its_files_through_the_view() {
    let root = std::env::temp_dir().join(format!("accipiter-pruning-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    DUCKLAKE.write_checked(&root).unwrap();
    let extension = literal(&DUCKLAKE.path_in(&root).to_string_lossy());
    let connection = Connection::open_in_memory().unwrap();
    connection
        .execute_batch(&format!("LOAD {extension};"))
        .unwrap();
    let physical = "gold.sales.orders__4f6c20f8";
    let (metadata, data) = partitioned(&connection, &root, physical);
    let sources = PublicationSources {
        publication: "4bf92f3577b34da6a3ce929d0e0e4736".to_owned(),
        databases: Vec::new(),
        catalogs: vec![AttachedCatalog {
            location: format!("ducklake:{metadata}"),
            pinned: PinnedSnapshot {
                snapshot_id: 3,
                data_path: Some(data),
            },
            relations: vec![relation("gold", "sales", "orders", physical)],
        }],
        default_database: None,
    };
    let mut attachment = Attachment::default();
    attachment.attach(&connection, &sources).unwrap();
    let sql = "SELECT sum(amount) FROM gold.sales.orders";
    let whole = analyzed(&connection, sql);
    assert!(whole.contains("Total Files Read: 5"), "{whole}");
    let one = analyzed(
        &connection,
        &format!("{sql} WHERE placed_on = DATE '2026-10-03'"),
    );
    assert!(one.contains("Total Files Read: 1"), "{one}");
    drop(connection);
    let _ = std::fs::remove_dir_all(&root);
}
