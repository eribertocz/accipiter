//! EXD-2.4 and EXD-4.5 through real worker processes for a `DuckLake` catalog of the Mergus
//! profile `shared`: its metadata catalog is a local `SQLite` file, `ducklake:sqlite:<file>`,
//! and its data is on local disk. The test builds the catalog with invented data (TST-3.5).

#![cfg(test)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use accipiter_executor_duckdb::fixtures::{write_ducklake, write_sqlite_ducklake};
use accipiter_executor_duckdb::{ExecutionError, PublishedTable, RecordBatch, WorkerPool};
use arrow::array::{Array, Int64Array};
use common::{
    Context, bigint, data_directory, declaration, ducklake_table, plan, pool_of, publication,
    run_in,
};

/// The total of `gold.main.orders`, a relation of three parts.
const TOTAL: &str = "SELECT CAST(sum(amount) AS BIGINT) AS total FROM gold.main.orders";

/// A catalog of the test with a `SQLite` metadata file.
struct Lake {
    metadata: PathBuf,
    data: PathBuf,
    extensions: PathBuf,
}

impl Lake {
    /// A new catalog in `directory`, whose orders total 3 at the returned snapshot.
    fn create(directory: &Path) -> (Self, u64) {
        let lake = Self {
            metadata: directory.join("gold.sqlite"),
            data: directory.join("gold-files"),
            extensions: directory.join("fixture-extensions"),
        };
        fs::create_dir_all(&lake.extensions).unwrap();
        let snapshot = lake.commit(
            "CREATE TABLE lake.\"gold.main.orders__4f6c20f8\" (id INTEGER, amount INTEGER); \
             INSERT INTO lake.\"gold.main.orders__4f6c20f8\" VALUES (1, 1), (2, 2);",
        );
        (lake, snapshot)
    }

    /// Commits `script` from a connection of the test, as Mergus does, and returns the latest
    /// snapshot.
    fn commit(&self, script: &str) -> u64 {
        write_sqlite_ducklake(&self.metadata, Some(&self.data), &self.extensions, script).unwrap()
    }

    /// The table `gold.main.orders` of the catalog `ducklake:sqlite:<file>` pinned at
    /// `snapshot`.
    fn orders(&self, snapshot: u64, with_data_path: bool) -> PublishedTable {
        let data_path = with_data_path.then_some(self.data.as_path());
        sqlite_table(&self.metadata, snapshot, data_path)
    }
}

/// The table `gold.main.orders` of the catalog whose `SQLite` metadata file is `metadata`.
fn sqlite_table(metadata: &Path, snapshot: u64, data_path: Option<&Path>) -> PublishedTable {
    let mut table = ducklake_table("gold.main.orders", metadata, snapshot, data_path);
    let location = format!("ducklake:sqlite:{}", metadata.to_string_lossy());
    table.location.clone_from(&location);
    if let Some(catalog) = table.catalog.as_mut() {
        catalog.location = location;
    }
    table
}

fn context(tables: Vec<PublishedTable>) -> Context {
    Context {
        publication: publication(tables),
        ..Context::default()
    }
}

fn total(pool: &WorkerPool, context: &Context) -> Result<i64, ExecutionError> {
    let plan = plan(
        TOTAL,
        &[("total", bigint(), true)],
        &["gold.main.orders"],
        serde_json::json!([]),
    );
    let batches = run_in(pool, &plan, context)?;
    Ok(first(&batches))
}

fn first(batches: &[RecordBatch]) -> i64 {
    let values = batches[0]
        .column(0)
        .as_any()
        .downcast_ref::<Int64Array>()
        .unwrap();
    values.value(0)
}

#[test]
fn exd_2_4_a_sqlite_catalog_is_read_at_the_snapshot_of_the_manifest_after_a_later_commit() {
    let declaration = declaration("ducklake-sqlite-pinned", 1, 100);
    let (lake, first_snapshot) = Lake::create(&data_directory(&declaration));
    let later = lake.commit(
        "INSERT INTO lake.\"gold.main.orders__4f6c20f8\" VALUES (3, 30); DELETE FROM lake.\"gold.main.orders__4f6c20f8\" WHERE id = 1;",
    );
    assert!(later > first_snapshot);
    let (pool, _) = pool_of(declaration);
    for with_data_path in [true, false] {
        assert_eq!(
            total(
                &pool,
                &context(vec![lake.orders(first_snapshot, with_data_path)])
            ),
            Ok(3),
            "data path given: {with_data_path}"
        );
        assert_eq!(
            total(&pool, &context(vec![lake.orders(later, with_data_path)])),
            Ok(32),
            "data path given: {with_data_path}"
        );
    }
}

#[test]
fn exd_2_4_mergus_commits_to_a_sqlite_catalog_a_worker_holds_attached() {
    let declaration = declaration("ducklake-sqlite-concurrent", 1, 100);
    let (lake, first_snapshot) = Lake::create(&data_directory(&declaration));
    let (pool, _) = pool_of(declaration);
    let pinned = context(vec![lake.orders(first_snapshot, true)]);
    assert_eq!(total(&pool, &pinned), Ok(3));
    let later = lake.commit("INSERT INTO lake.\"gold.main.orders__4f6c20f8\" VALUES (3, 30);");
    assert!(later > first_snapshot, "the commit succeeds");
    assert_eq!(
        total(&pool, &pinned),
        Ok(3),
        "the next request still reads at its snapshot"
    );
    let again = lake.commit("INSERT INTO lake.\"gold.main.orders__4f6c20f8\" VALUES (4, 400);");
    assert!(again > later);
    assert_eq!(
        total(&pool, &context(vec![lake.orders(again, true)])),
        Ok(433)
    );
}

#[test]
fn exd_4_5_a_sqlite_catalog_location_with_a_quote_is_attached_as_a_literal() {
    let declaration = declaration("ducklake-sqlite-quote", 1, 100);
    let directory = data_directory(&declaration).join("it's'); --");
    fs::create_dir_all(&directory).unwrap();
    let (lake, snapshot) = Lake::create(&directory);
    let (pool, _) = pool_of(declaration);
    assert_eq!(
        total(&pool, &context(vec![lake.orders(snapshot, true)])),
        Ok(3)
    );
}

#[test]
fn exd_4_5_a_sqlite_catalog_whose_file_is_not_sqlite_is_an_engine_mismatch() {
    let declaration = declaration("ducklake-sqlite-mismatch", 1, 100);
    let directory = data_directory(&declaration);
    let extensions = directory.join("fixture-extensions");
    fs::create_dir_all(&extensions).unwrap();
    let metadata = directory.join("gold.ducklake");
    let snapshot = write_ducklake(
        &metadata,
        None,
        &extensions,
        "CREATE TABLE lake.\"gold.main.orders__4f6c20f8\" (id INTEGER, amount INTEGER);",
    )
    .unwrap();
    let (pool, _) = pool_of(declaration);
    assert_eq!(
        total(
            &pool,
            &context(vec![sqlite_table(&metadata, snapshot, None)])
        ),
        Err(ExecutionError::SourceEngineMismatch)
    );
}
