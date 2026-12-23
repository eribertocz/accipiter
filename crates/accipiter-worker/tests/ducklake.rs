//! EXD-2.4 and EXD-4.4 to EXD-4.7 through real worker processes: a `DuckLake` catalog with a
//! local `DuckDB` metadata file and local data, built by the test with invented data, is read at
//! the snapshot of the publication.

#![cfg(test)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use accipiter_executor_duckdb::fixtures::{create_database, write_ducklake};
use accipiter_executor_duckdb::{ExecutionError, RecordBatch, UtcTimestamp, WorkerPool};
use arrow::array::{Array, Int64Array};
use common::{
    Context, bigint, data_directory, declaration, ducklake_table, live_table, physical, plan,
    plan_with_versions, pool_of, publication, run_in,
};

/// The total of `gold.main.orders`, a relation of three parts.
const TOTAL: &str = "SELECT CAST(sum(amount) AS BIGINT) AS total FROM gold.main.orders";

/// A catalog of the test: its metadata file, its data directory and the snapshots it commits.
struct Lake {
    metadata: PathBuf,
    data: PathBuf,
    extensions: PathBuf,
}

impl Lake {
    /// A new catalog in `directory`, whose orders total 3 at the returned snapshot.
    fn create(directory: &Path) -> (Self, u64) {
        let lake = Self {
            metadata: directory.join("gold.ducklake"),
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

    /// Commits `script` and returns the latest snapshot.
    fn commit(&self, script: &str) -> u64 {
        write_ducklake(&self.metadata, Some(&self.data), &self.extensions, script).unwrap()
    }

    /// The table `gold.main.orders` pinned at `snapshot`.
    fn orders(
        &self,
        snapshot: u64,
        with_data_path: bool,
    ) -> accipiter_executor_duckdb::PublishedTable {
        let data_path = with_data_path.then_some(self.data.as_path());
        ducklake_table("gold.main.orders", &self.metadata, snapshot, data_path)
    }
}

fn context(tables: Vec<accipiter_executor_duckdb::PublishedTable>) -> Context {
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

/// Makes the worker of `pool` read a publication without the catalog, so that it detaches it
/// (EXD-4.8): a `DuckDB` metadata file attached read-only is locked against writers.
fn detach(pool: &WorkerPool) {
    let plan = plan(
        "SELECT CAST(1 AS BIGINT) AS one",
        &[("one", bigint(), false)],
        &[],
        serde_json::json!([]),
    );
    assert_eq!(first(&run_in(pool, &plan, &Context::default()).unwrap()), 1);
}

#[test]
fn exd_4_4_the_pinned_snapshot_is_read_after_mergus_commits_a_later_one() {
    let declaration = declaration("ducklake-pinned", 1, 100);
    let (lake, first_snapshot) = Lake::create(&data_directory(&declaration));
    let (pool, _) = pool_of(declaration);
    let pinned = context(vec![lake.orders(first_snapshot, true)]);
    assert_eq!(total(&pool, &pinned), Ok(3));
    detach(&pool);
    let later = lake.commit(
        "INSERT INTO lake.\"gold.main.orders__4f6c20f8\" VALUES (3, 30); DELETE FROM lake.\"gold.main.orders__4f6c20f8\" WHERE id = 1;",
    );
    assert!(later > first_snapshot);
    assert_eq!(
        total(&pool, &pinned),
        Ok(3),
        "the session keeps its version"
    );
    assert_eq!(
        total(&pool, &context(vec![lake.orders(later, true)])),
        Ok(32)
    );
    assert_eq!(
        total(&pool, &pinned),
        Ok(3),
        "attached again at its snapshot"
    );
}

#[test]
fn exd_4_5_a_catalog_with_a_local_data_path_is_read_at_the_snapshot_of_the_manifest() {
    let declaration = declaration("ducklake-data-path", 1, 100);
    let (lake, snapshot) = Lake::create(&data_directory(&declaration));
    lake.commit("INSERT INTO lake.\"gold.main.orders__4f6c20f8\" VALUES (3, 100);");
    let (pool, _) = pool_of(declaration);
    assert_eq!(
        total(&pool, &context(vec![lake.orders(snapshot, true)])),
        Ok(3)
    );
}

#[test]
fn exd_4_5_without_a_data_path_the_data_path_of_the_catalog_metadata_applies() {
    let declaration = declaration("ducklake-no-data-path", 1, 100);
    let (lake, snapshot) = Lake::create(&data_directory(&declaration));
    lake.commit("INSERT INTO lake.\"gold.main.orders__4f6c20f8\" VALUES (3, 100);");
    let (pool, _) = pool_of(declaration);
    assert_eq!(
        total(&pool, &context(vec![lake.orders(snapshot, false)])),
        Ok(3)
    );
}

#[test]
fn exd_4_5_a_location_and_a_data_path_with_a_quote_are_attached_as_literals() {
    let declaration = declaration("ducklake-quote", 1, 100);
    let directory = data_directory(&declaration).join("it's'); --");
    fs::create_dir_all(&directory).unwrap();
    let (lake, snapshot) = Lake::create(&directory);
    let (pool, _) = pool_of(declaration);
    assert_eq!(
        total(&pool, &context(vec![lake.orders(snapshot, true)])),
        Ok(3)
    );
    assert_eq!(
        total(&pool, &context(vec![lake.orders(snapshot, false)])),
        Ok(3)
    );
}

#[test]
fn exd_4_5_a_relation_of_two_parts_reads_the_catalog_as_the_default_database() {
    let declaration = declaration("ducklake-default", 1, 100);
    let (lake, snapshot) = Lake::create(&data_directory(&declaration));
    let (pool, _) = pool_of(declaration);
    let mut table = ducklake_table("main.orders", &lake.metadata, snapshot, Some(&lake.data));
    table.physical = physical("gold.main.orders");
    let plan = plan(
        "SELECT CAST(sum(amount) AS BIGINT) AS total FROM main.orders",
        &[("total", bigint(), true)],
        &["main.orders"],
        serde_json::json!([]),
    );
    let batches = run_in(&pool, &plan, &context(vec![table])).unwrap();
    assert_eq!(first(&batches), 3);
}

#[test]
fn exd_2_4_a_catalog_of_another_form_is_not_supported_and_the_publication_is_still_served() {
    let declaration = declaration("ducklake-forms", 1, 100);
    let directory = data_directory(&declaration);
    let (lake, snapshot) = Lake::create(&directory);
    let live = directory.join("live.duckdb");
    create_database(
        &live,
        &[],
        "CREATE TABLE entries (n BIGINT); INSERT INTO entries VALUES (5);",
    )
    .unwrap();
    let (pool, _) = pool_of(declaration);
    let mut postgres = lake.orders(snapshot, false);
    let postgres_location = "ducklake:postgres:dbname=gold".to_owned();
    postgres.location.clone_from(&postgres_location);
    postgres.catalog.as_mut().unwrap().location = postgres_location;
    let mut remote_data = lake.orders(snapshot, false);
    remote_data.catalog.as_mut().unwrap().data_path = Some("s3://lake/gold/".to_owned());
    let live_plan = plan(
        "SELECT n FROM silver.main.entries",
        &[("n", bigint(), true)],
        &["silver.main.entries"],
        serde_json::json!([]),
    );
    for unsupported in [postgres, remote_data] {
        let context = context(vec![unsupported, live_table("silver.main.entries", &live)]);
        assert_eq!(
            total(&pool, &context),
            Err(ExecutionError::PinKindUnsupported)
        );
        assert_eq!(first(&run_in(&pool, &live_plan, &context).unwrap()), 5);
    }
}

#[test]
fn exd_4_5_a_snapshot_id_that_is_not_an_integer_is_not_attached() {
    let declaration = declaration("ducklake-snapshot-text", 1, 100);
    let (lake, snapshot) = Lake::create(&data_directory(&declaration));
    let (pool, _) = pool_of(declaration);
    let mut table = lake.orders(snapshot, true);
    table.catalog.as_mut().unwrap().snapshot_id = format!("{snapshot}; DROP");
    assert_eq!(
        total(&pool, &context(vec![table])),
        Err(ExecutionError::PinKindUnsupported)
    );
}

#[test]
fn exd_4_6_a_version_of_the_plan_that_is_not_the_data_token_is_rexe_04_without_executing() {
    let declaration = declaration("ducklake-guarantee", 1, 100);
    let (lake, snapshot) = Lake::create(&data_directory(&declaration));
    let (pool, _) = pool_of(declaration);
    let raising =
        "SELECT CAST(error('RDER-01: executed') AS BIGINT) AS total FROM gold.main.orders";
    let versions = |version: String| {
        plan_with_versions(
            raising,
            &[("total", bigint(), true)],
            &["gold.main.orders"],
            serde_json::json!([]),
            serde_json::json!([{"source": "gold.main.orders", "period": "*", "version": {"origin": "ducklake:test", "snapshot": version}}]),
        )
    };
    let context = context(vec![lake.orders(snapshot, true)]);
    let mismatch = run_in(&pool, &versions(format!("{}", snapshot + 1)), &context);
    assert_eq!(mismatch.err(), Some(ExecutionError::VersionMismatch));
    let matching = run_in(&pool, &versions(snapshot.to_string()), &context);
    assert!(
        matches!(matching, Err(ExecutionError::Runtime(_))),
        "executed once it holds"
    );
    let mut moved_pin = lake.orders(snapshot, true);
    moved_pin.pin.snapshot_id = Some((snapshot + 1).to_string());
    assert_eq!(
        total(
            &pool,
            &Context {
                publication: publication(vec![moved_pin]),
                ..Context::default()
            }
        ),
        Err(ExecutionError::VersionMismatch)
    );
}

#[test]
fn exd_4_7_a_version_outside_the_window_or_gone_from_the_store_has_expired() {
    let declaration = declaration("ducklake-expired", 1, 100);
    let (lake, snapshot) = Lake::create(&data_directory(&declaration));
    let (pool, _) = pool_of(declaration);
    let mut past = context(vec![lake.orders(snapshot, true)]);
    past.publication.readable_until = UtcTimestamp::from_unix_nanoseconds(-1);
    assert_eq!(total(&pool, &past), Err(ExecutionError::VersionExpired));
    let unknown = lake.orders(snapshot + 1_000, true);
    assert_eq!(
        total(&pool, &context(vec![unknown])),
        Err(ExecutionError::VersionExpired)
    );
    fs::remove_dir_all(&lake.data).unwrap();
    fs::create_dir_all(&lake.data).unwrap();
    assert_eq!(
        total(&pool, &context(vec![lake.orders(snapshot, true)])),
        Err(ExecutionError::VersionExpired)
    );
}

#[test]
fn exd_4_7_a_catalog_the_store_does_not_have_is_unavailable_not_expired() {
    let declaration = declaration("ducklake-unavailable", 1, 100);
    let directory = data_directory(&declaration);
    let (pool, _) = pool_of(declaration);
    let missing = ducklake_table(
        "gold.main.orders",
        &directory.join("absent.ducklake"),
        1,
        None,
    );
    assert_eq!(
        total(&pool, &context(vec![missing])),
        Err(ExecutionError::SourceUnavailable)
    );
}
