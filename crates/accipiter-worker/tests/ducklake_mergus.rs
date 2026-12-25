//! EXD-2.4 test case 30 through real worker processes: a `DuckLake` catalog of each supported
//! form, `ducklake:<file>` (Mergus profile `local`) and `ducklake:sqlite:<file>` (Mergus profile
//! `shared`), as the manifest examples of Mergus name them, written by the `DuckDB` version that
//! Mergus pins, is read at the `snapshot_id` of the manifest.
//!
//! The `DuckDB` version Mergus pins is read from its `Cargo.lock` at the pinned commit (TST-3.5,
//! `target/upstream/mergus/<commit>/`); the test checks it is the version Accipiter pins, so a
//! catalog written by the fixtures of this repository, with that same version and the same
//! signed `ducklake` extension, is a catalog Mergus writes. The data is invented. Without the
//! upstream data the test prints one skip line, or fails when `CI` is set.

#![cfg(test)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use accipiter_executor_duckdb::fixtures::{write_ducklake, write_sqlite_ducklake};
use accipiter_executor_duckdb::{PublishedTable, RecordBatch};
use arrow::array::{Array, Int64Array};
use common::{
    Context, bigint, data_directory, declaration, ducklake_table, plan, pool_of, publication,
    run_in,
};

/// The Mergus commit of TEC-3, as `scripts/ci/fetch_upstream.py` pins it.
const MERGUS_COMMIT: &str = "18500eee8b6f0ca7aefe2bed6f863f5e76606696";

/// The root of the workspace.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .to_path_buf()
}

/// The version of the package `duckdb` in the lock file `lock`.
fn duckdb_version(lock: &str) -> String {
    let mut lines = lock.lines();
    while let Some(line) = lines.next() {
        if line == "name = \"duckdb\"" {
            let version = lines.next().unwrap();
            return version
                .trim_start_matches("version = \"")
                .trim_end_matches('"')
                .to_owned();
        }
    }
    panic!("no duckdb in the lock file")
}

/// The lock file of Mergus at its pinned commit, or `None`, with one skip line, outside CI.
fn mergus_lock() -> Option<String> {
    let path = workspace()
        .join("target/upstream/mergus")
        .join(MERGUS_COMMIT)
        .join("Cargo.lock");
    match fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(_) if std::env::var_os("CI").is_none() => {
            println!(
                "skip exd_2_4 case 30 (no {}: run `just upstream`)",
                path.display()
            );
            None
        }
        Err(error) => panic!("{}: {error}", path.display()),
    }
}

/// The table `gold.main.orders` of the catalog at `location`, whose metadata file is `metadata`.
fn orders(location: &str, metadata: &Path, snapshot: u64, data: &Path) -> PublishedTable {
    let mut table = ducklake_table("gold.main.orders", metadata, snapshot, Some(data));
    table.location = location.to_owned();
    if let Some(catalog) = table.catalog.as_mut() {
        catalog.location = location.to_owned();
    }
    table
}

fn first(batches: &[RecordBatch]) -> i64 {
    let values = batches[0]
        .column(0)
        .as_any()
        .downcast_ref::<Int64Array>()
        .unwrap();
    values.value(0)
}

/// A catalog of each supported form in `directory`, written by the fixtures with an invented
/// table whose orders total 3 at the returned snapshot and 33 at a later one: its location, its
/// metadata file, its data directory and that snapshot.
fn catalogs(directory: &Path) -> [(String, PathBuf, PathBuf, u64); 2] {
    let extensions = directory.join("fixture-extensions");
    fs::create_dir_all(&extensions).unwrap();
    let script = "CREATE TABLE lake.\"gold.main.orders__4f6c20f8\" (id INTEGER, amount INTEGER); \
                  INSERT INTO lake.\"gold.main.orders__4f6c20f8\" VALUES (1, 1), (2, 2);";
    let later = "INSERT INTO lake.\"gold.main.orders__4f6c20f8\" VALUES (3, 30);";
    let (local, local_data) = (
        directory.join("gold.ducklake"),
        directory.join("local-files"),
    );
    let (shared, shared_data) = (
        directory.join("gold.sqlite"),
        directory.join("shared-files"),
    );
    let local_snapshot = write_ducklake(&local, Some(&local_data), &extensions, script).unwrap();
    write_ducklake(&local, Some(&local_data), &extensions, later).unwrap();
    let shared_snapshot =
        write_sqlite_ducklake(&shared, Some(&shared_data), &extensions, script).unwrap();
    write_sqlite_ducklake(&shared, Some(&shared_data), &extensions, later).unwrap();
    [
        (
            format!("ducklake:{}", local.to_string_lossy()),
            local,
            local_data,
            local_snapshot,
        ),
        (
            format!("ducklake:sqlite:{}", shared.to_string_lossy()),
            shared,
            shared_data,
            shared_snapshot,
        ),
    ]
}

#[test]
fn exd_2_4_case_30_a_catalog_of_each_form_written_by_the_duckdb_of_mergus_is_read() {
    let script = fs::read_to_string(workspace().join("scripts/ci/fetch_upstream.py")).unwrap();
    assert!(
        script.contains(MERGUS_COMMIT),
        "the Mergus commit of fetch_upstream.py"
    );
    let Some(lock) = mergus_lock() else {
        return;
    };
    let ours = fs::read_to_string(workspace().join("Cargo.lock")).unwrap();
    assert_eq!(duckdb_version(&lock), duckdb_version(&ours));
    let declaration = declaration("ducklake-mergus", 1, 100);
    let forms = catalogs(&data_directory(&declaration));
    let (pool, _) = pool_of(declaration);
    let total = plan(
        "SELECT CAST(sum(amount) AS BIGINT) AS total FROM gold.main.orders",
        &[("total", bigint(), true)],
        &["gold.main.orders"],
        serde_json::json!([]),
    );
    for (location, metadata, data, snapshot) in forms {
        let context = Context {
            publication: publication(vec![orders(&location, &metadata, snapshot, &data)]),
            ..Context::default()
        };
        let batches = run_in(&pool, &total, &context).unwrap();
        assert_eq!(first(&batches), 3, "{location}");
    }
}
