//! EXD-4 through real worker processes: the databases of a publication are attached read-only
//! under the names of EXD-4.1, checked for their type, and read for one publication at a time.

#![cfg(test)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use accipiter_executor_duckdb::fixtures::create_database;
use accipiter_executor_duckdb::{ExecutionError, PinKind, RecordBatch, UtcTimestamp};
use arrow::array::{Array, BooleanArray, Int32Array, StringArray};
use common::{
    Context, Keys, bigint, data_directory, declaration, integer, live_table, plan, pool_of,
    publication, run_in, text,
};

/// Creates the `DuckDB` file `name` in `directory` from `script`.
fn database(directory: &Path, name: &str, script: &str) -> PathBuf {
    let file = directory.join(name);
    create_database(&file, &[], script).unwrap();
    file
}

fn integers(batches: &[RecordBatch], column: usize) -> Vec<i32> {
    batches
        .iter()
        .flat_map(|batch| {
            let values = batch
                .column(column)
                .as_any()
                .downcast_ref::<Int32Array>()
                .unwrap();
            values.iter().map(Option::unwrap).collect::<Vec<_>>()
        })
        .collect()
}

fn orders_script(amount: i32) -> String {
    format!(
        "CREATE SCHEMA shop; CREATE TABLE shop.orders (id INTEGER, amount INTEGER); \
         INSERT INTO shop.orders VALUES (1, {amount}), (2, {amount});"
    )
}

#[test]
fn exd_4_1_two_part_relations_read_the_default_database_and_three_part_ones_their_catalog() {
    let declaration = declaration("names", 1, 100);
    let directory = data_directory(&declaration);
    let shop = database(&directory, "shop-data.duckdb", &orders_script(10));
    let gold = database(
        &directory,
        "gold-data.duckdb",
        "CREATE TABLE entries (n INTEGER); INSERT INTO entries VALUES (5);",
    );
    let (pool, _) = pool_of(declaration);
    let context = Context {
        publication: publication(vec![
            live_table("shop.orders", &shop),
            live_table("gold.main.entries", &gold),
        ]),
        ..Context::default()
    };
    let sql = "SELECT CAST(sum(o.amount) + max(e.n) AS INTEGER) AS total \
               FROM \"shop\".\"orders\" AS o, \"gold\".\"main\".\"entries\" AS e";
    let plan = plan(
        sql,
        &[("total", integer(), true)],
        &["gold.main.entries", "shop.orders"],
        serde_json::json!([]),
    );
    assert_eq!(integers(&run_in(&pool, &plan, &context).unwrap(), 0), [25]);
}

#[test]
fn exd_4_2_every_source_is_attached_read_only() {
    let declaration = declaration("read-only", 1, 100);
    let directory = data_directory(&declaration);
    let shop = database(&directory, "shop-data.duckdb", &orders_script(10));
    let before = fs::read(&shop).unwrap();
    let (pool, _) = pool_of(declaration);
    let context = Context {
        publication: publication(vec![live_table("shop.orders", &shop)]),
        ..Context::default()
    };
    let sql = "SELECT readonly FROM duckdb_databases() WHERE database_name = 'test:data'";
    let boolean = serde_json::json!({"kind": "boolean"});
    let plan = plan(
        sql,
        &[("readonly", boolean, true)],
        &["shop.orders"],
        serde_json::json!([]),
    );
    let batches = run_in(&pool, &plan, &context).unwrap();
    let readonly = batches[0]
        .column(0)
        .as_any()
        .downcast_ref::<BooleanArray>()
        .unwrap();
    assert!(readonly.value(0));
    drop(pool);
    assert_eq!(fs::read(&shop).unwrap(), before);
}

#[test]
fn exd_4_8_a_worker_detaches_one_publication_to_read_another() {
    let declaration = declaration("publications", 1, 100);
    let directory = data_directory(&declaration);
    let first = database(&directory, "first.duckdb", &orders_script(1));
    let second = database(&directory, "second.duckdb", &orders_script(2));
    let (pool, _) = pool_of(declaration);
    let sql = "SELECT CAST(sum(amount) AS INTEGER) AS total FROM \"shop\".\"orders\"";
    let plan = plan(
        sql,
        &[("total", integer(), true)],
        &["shop.orders"],
        serde_json::json!([]),
    );
    for (file, expected) in [(&first, 2), (&second, 4), (&first, 2)] {
        let mut context = Context {
            publication: publication(vec![live_table("shop.orders", file)]),
            ..Context::default()
        };
        context.publication.id = file.to_string_lossy().into_owned();
        assert_eq!(
            integers(&run_in(&pool, &plan, &context).unwrap(), 0),
            [expected]
        );
    }
}

#[test]
fn exd_4_9_a_live_duckdb_file_is_read_and_other_tables_are_not() {
    let declaration = declaration("live", 1, 100);
    let directory = data_directory(&declaration);
    let shop = database(&directory, "shop-data.duckdb", &orders_script(3));
    let (pool, _) = pool_of(declaration);
    let mut pinned = live_table("shop.balances", Path::new("s3://lake/gold/"));
    pinned.pin.kind = PinKind::DucklakeSnapshot;
    pinned.engine = "ducklake".to_owned();
    let context = Context {
        publication: publication(vec![live_table("shop.orders", &shop), pinned]),
        ..Context::default()
    };
    let sql = "SELECT CAST(count(*) AS INTEGER) AS n FROM \"shop\".\"orders\"";
    let readable = plan(
        sql,
        &[("n", integer(), true)],
        &["shop.orders"],
        serde_json::json!([]),
    );
    assert_eq!(
        integers(&run_in(&pool, &readable, &context).unwrap(), 0),
        [2]
    );
    let needs_pinned = plan(
        sql,
        &[("n", integer(), true)],
        &["shop.balances"],
        serde_json::json!([]),
    );
    assert_eq!(
        run_in(&pool, &needs_pinned, &context).unwrap_err(),
        ExecutionError::PinKindUnsupported
    );
}

#[test]
fn exd_4_10_a_source_of_another_type_is_refused_before_it_is_read() {
    let declaration = declaration("mismatch", 1, 100);
    let directory = data_directory(&declaration);
    let not_duckdb = directory.join("orders.parquet");
    fs::write(&not_duckdb, b"PAR1 this is not a DuckDB database file").unwrap();
    let (pool, _) = pool_of(declaration);
    let context = Context {
        publication: publication(vec![live_table("shop.orders", &not_duckdb)]),
        ..Context::default()
    };
    let plan = plan(
        "SELECT 1 AS n",
        &[("n", integer(), false)],
        &["shop.orders"],
        serde_json::json!([]),
    );
    assert_eq!(
        run_in(&pool, &plan, &context).unwrap_err(),
        ExecutionError::SourceEngineMismatch
    );
}

#[test]
fn exd_6_7_a_source_that_cannot_be_read_is_unavailable() {
    let declaration = declaration("unavailable", 1, 100);
    let directory = data_directory(&declaration);
    let (pool, _) = pool_of(declaration);
    let context = Context {
        publication: publication(vec![live_table(
            "shop.orders",
            &directory.join("gone.duckdb"),
        )]),
        ..Context::default()
    };
    let plan = plan(
        "SELECT 1 AS n",
        &[("n", integer(), false)],
        &["shop.orders"],
        serde_json::json!([]),
    );
    assert_eq!(
        run_in(&pool, &plan, &context).unwrap_err(),
        ExecutionError::SourceUnavailable
    );
    let sql = plan_counting_orders();
    let missing = Context::default();
    assert_eq!(
        run_in(&pool, &sql, &missing).unwrap_err(),
        ExecutionError::SourceUnavailable
    );
}

fn plan_counting_orders() -> accipiter_executor_duckdb::ExecutablePlan {
    plan(
        "SELECT count(*) AS n FROM \"shop\".\"orders\"",
        &[("n", bigint(), false)],
        &["shop.orders"],
        serde_json::json!([]),
    )
}

#[test]
fn exd_4_7_after_readable_until_the_request_fails() {
    let declaration = declaration("expired", 1, 100);
    let directory = data_directory(&declaration);
    let shop = database(&directory, "shop-data.duckdb", &orders_script(3));
    let (pool, _) = pool_of(declaration);
    let mut context = Context {
        publication: publication(vec![live_table("shop.orders", &shop)]),
        ..Context::default()
    };
    context.publication.readable_until = UtcTimestamp::from_unix_nanoseconds(-1);
    assert_eq!(
        run_in(&pool, &plan_counting_orders(), &context).unwrap_err(),
        ExecutionError::VersionExpired
    );
}

#[test]
fn exd_4_13_an_encrypted_source_is_read_with_its_key_only() {
    let declaration = declaration("encrypted", 1, 100);
    let directory = data_directory(&declaration);
    let encrypted = directory.join("encrypted.duckdb");
    // Test data only: without the `httpfs` extension, the engine writes an encrypted file with
    // its built-in cryptography only when told to; it reads one read-only without it.
    let script = format!(
        "SET force_mbedtls_unsafe = 'true'; ATTACH '{}' AS sealed (ENCRYPTION_KEY 'invented-key-1'); \
         CREATE SCHEMA sealed.shop; CREATE TABLE sealed.shop.orders (id INTEGER); \
         INSERT INTO sealed.shop.orders VALUES (1); DETACH sealed;",
        encrypted.to_string_lossy().replace('\'', "''")
    );
    create_database(&directory.join("scratch.duckdb"), &[], &script).unwrap();
    let (pool, _) = pool_of(declaration);
    let mut table = live_table("shop.orders", &encrypted);
    table.encrypted = true;
    let mut context = Context {
        publication: publication(vec![table]),
        keys: Keys(Some("invented-key-1")),
        ..Context::default()
    };
    let batches = run_in(&pool, &plan_counting_orders(), &context).unwrap();
    assert_eq!(batches[0].num_rows(), 1);
    context.keys = Keys(Some("another-key"));
    context.publication.id = "another".to_owned();
    let failure = run_in(&pool, &plan_counting_orders(), &context).unwrap_err();
    assert_eq!(failure, ExecutionError::SourceUnavailable);
    assert!(!format!("{failure:?}").contains("another-key"));
    context.keys = Keys(None);
    assert_eq!(
        run_in(&pool, &plan_counting_orders(), &context).unwrap_err(),
        ExecutionError::SourceUnavailable
    );
}

#[test]
fn exd_4_3_no_credential_reaches_the_messages_of_the_engine() {
    let declaration = declaration("credentials", 1, 100);
    let directory = data_directory(&declaration);
    let shop = database(&directory, "shop-data.duckdb", &orders_script(3));
    let (pool, _) = pool_of(declaration);
    let mut table = live_table("shop.orders", &shop);
    table.encrypted = true;
    let context = Context {
        publication: publication(vec![table]),
        keys: Keys(Some("secret-key-material")),
        ..Context::default()
    };
    let sql = "SELECT CAST(name AS VARCHAR) AS name FROM duckdb_secrets()";
    let plan = plan(
        sql,
        &[("name", text(), true)],
        &["shop.orders"],
        serde_json::json!([]),
    );
    let outcome = run_in(&pool, &plan, &context);
    let shown = format!("{outcome:?}");
    assert!(!shown.contains("secret-key-material"), "{shown}");
    if let Ok(batches) = outcome {
        let names = batches[0]
            .column(0)
            .as_any()
            .downcast_ref::<StringArray>()
            .unwrap();
        assert_eq!(names.len(), 0);
    }
}

#[test]
fn exd_4_1_a_relation_read_without_columns_is_attached_and_others_raise_nothing() {
    let declaration = declaration("unnamed", 1, 100);
    let directory = data_directory(&declaration);
    let shop = database(&directory, "shop-data.duckdb", &orders_script(3));
    let not_duckdb = directory.join("other.parquet");
    fs::write(&not_duckdb, b"PAR1 not a DuckDB database file").unwrap();
    let (pool, _) = pool_of(declaration);
    let context = Context {
        publication: publication(vec![
            live_table("shop.orders", &shop),
            live_table("other.main.broken", &not_duckdb),
        ]),
        ..Context::default()
    };
    let sql = "SELECT count(*) AS n FROM \"shop\".\"orders\"";
    let plan = plan(sql, &[("n", bigint(), false)], &[], serde_json::json!([]));
    let batches = run_in(&pool, &plan, &context).unwrap();
    assert_eq!(batches[0].num_rows(), 1);
}
