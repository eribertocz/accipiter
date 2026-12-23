//! EXD-4.1, EXD-4.1b and EXD-4.6 through real worker processes: the names the SQL reads the
//! tables of a `DuckLake` catalog by, over catalogs with a local metadata file whose tables are
//! stored as Mergus stores them, each under one identifier with dots. The data are invented.

#![cfg(test)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use accipiter_executor_duckdb::fixtures::write_ducklake;
use accipiter_executor_duckdb::{ExecutablePlan, ExecutionError, PublishedTable, WorkerPool};
use arrow::array::Int64Array;
use common::{
    Context, bigint, data_directory, declaration, ducklake_table, physical, plan,
    plan_with_versions, pool_of, publication, run_in,
};

const ORDERS: &str = "gold.main.orders";
const CUSTOMERS: &str = "gold.main.customers";
/// How many views and schemas of the executor the engine holds, and how many databases.
const HELD: &str = "SELECT (SELECT count(*) FROM duckdb_views() WHERE NOT internal) * 100 \
                    + (SELECT count(*) FROM duckdb_databases() WHERE NOT internal) AS n";

/// A catalog of the test: its metadata file, its data directory and the extensions that write it.
struct Lake {
    metadata: PathBuf,
    data: PathBuf,
    extensions: PathBuf,
}

impl Lake {
    /// The catalog `name` of `directory`, not written yet.
    fn new(directory: &Path, name: &str) -> Self {
        let extensions = directory.join("fixture-extensions");
        fs::create_dir_all(&extensions).unwrap();
        Self {
            metadata: directory.join(format!("{name}.ducklake")),
            data: directory.join(format!("{name}-files")),
            extensions,
        }
    }

    /// A catalog with two orders, of 1 and 2, and one customer, and its snapshot.
    fn with_two_tables(directory: &Path, name: &str) -> (Self, u64) {
        let lake = Self::new(directory, name);
        let snapshot = lake.commit(&format!(
            "CREATE TABLE lake.{orders} AS SELECT * FROM (VALUES (1, 7, 1), (2, 7, 2)) \
             AS row (id, customer_id, amount); \
             CREATE TABLE lake.{customers} AS SELECT 7 AS customer_id;",
            orders = quoted(&physical(ORDERS)),
            customers = quoted(&physical(CUSTOMERS)),
        ));
        (lake, snapshot)
    }

    /// Commits `script` and returns the latest snapshot.
    fn commit(&self, script: &str) -> u64 {
        write_ducklake(&self.metadata, Some(&self.data), &self.extensions, script).unwrap()
    }

    /// The table `name` pinned at `snapshot`.
    fn table(&self, name: &str, snapshot: u64) -> PublishedTable {
        ducklake_table(name, &self.metadata, snapshot, Some(&self.data))
    }
}

/// `name` as one quoted identifier.
fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn context(tables: Vec<PublishedTable>) -> Context {
    Context {
        publication: publication(tables),
        ..Context::default()
    }
}

/// A plan of `sql`, whose one column is an integer, over `sources`, tied to no data version.
fn number(sql: &str, sources: &[&str]) -> ExecutablePlan {
    let columns = [("n", bigint(), true)];
    plan(sql, &columns, sources, serde_json::json!([]))
}

/// A plan of `sql` that lists no column, tied to `versions`, `(source, period, snapshot)`.
fn with_versions(sql: &str, versions: &[(&str, &str, &str)]) -> ExecutablePlan {
    let versions: Vec<serde_json::Value> = versions
        .iter()
        .map(|(source, period, snapshot)| {
            serde_json::json!({"source": source, "period": period,
                "version": {"origin": "ducklake:test", "snapshot": snapshot}})
        })
        .collect();
    let columns = [("n", bigint(), true)];
    let none = serde_json::json!([]);
    plan_with_versions(sql, &columns, &[], none, serde_json::json!(versions))
}

/// The one integer of `plan` in `pool` with `context`.
fn value(
    pool: &WorkerPool,
    plan: &ExecutablePlan,
    context: &Context,
) -> Result<i64, ExecutionError> {
    let batches = run_in(pool, plan, context)?;
    let column = batches[0].column(0).as_any();
    Ok(column.downcast_ref::<Int64Array>().unwrap().value(0))
}

#[test]
fn exd_4_1b_columns_a_count_of_rows_alone_and_a_join_read_the_physical_tables() {
    let declaration = declaration("names-read", 1, 100);
    let (lake, snapshot) = Lake::with_two_tables(&data_directory(&declaration), "gold");
    let (pool, _) = pool_of(declaration);
    let context = context(vec![
        lake.table(ORDERS, snapshot),
        lake.table(CUSTOMERS, snapshot),
    ]);
    let amount = number(
        "SELECT CAST(sum(amount) AS BIGINT) AS n FROM gold.main.orders",
        &[ORDERS],
    );
    assert_eq!(value(&pool, &amount, &context), Ok(3));
    let version = snapshot.to_string();
    let count = with_versions(
        "SELECT COUNT(*) AS n FROM gold.main.orders",
        &[(ORDERS, "*", &version)],
    );
    assert_eq!(value(&pool, &count, &context), Ok(2));
    let join = "SELECT COUNT(*) AS n FROM gold.main.orders AS o \
                JOIN gold.main.customers AS c ON o.customer_id = c.customer_id";
    assert_eq!(
        value(&pool, &number(join, &[ORDERS, CUSTOMERS]), &context),
        Ok(2)
    );
    assert_eq!(
        value(&pool, &number(join, &[ORDERS]), &context),
        Ok(2),
        "without data versions, a table no list of the plan names has its name too"
    );
}

#[test]
fn exd_4_1b_quotes_in_the_physical_name_and_in_the_parts_of_the_source_stay_in_the_name() {
    let declaration = declaration("names-quotes", 1, 100);
    let lake = Lake::new(&data_directory(&declaration), "gold");
    let stored = "gold.it's.\"orders\"; DROP__4f6c20f8";
    let snapshot = lake.commit(&format!(
        "CREATE TABLE lake.{table} (n BIGINT); INSERT INTO lake.{table} VALUES (5);",
        table = quoted(stored)
    ));
    let (pool, _) = pool_of(declaration);
    let source = "go\"l'd.it's\"; --.or\"\"de'rs";
    let mut table = lake.table(source, snapshot);
    table.physical = stored.to_owned();
    let relation: Vec<String> = source.split('.').map(quoted).collect();
    let sql = format!("SELECT n FROM {}", relation.join("."));
    assert_eq!(
        value(&pool, &number(&sql, &[source]), &context(vec![table])),
        Ok(5)
    );
}

#[test]
fn exd_4_1b_a_physical_table_the_catalog_lacks_fails_only_the_requests_that_need_it() {
    let declaration = declaration("names-missing", 1, 100);
    let (lake, snapshot) = Lake::with_two_tables(&data_directory(&declaration), "gold");
    let (pool, _) = pool_of(declaration);
    let mut missing = lake.table("gold.main.returns", snapshot);
    missing.physical = "gold.main.returns__ffffffff".to_owned();
    let context = context(vec![missing, lake.table(ORDERS, snapshot)]);
    let orders = number("SELECT COUNT(*) AS n FROM gold.main.orders", &[ORDERS]);
    let returns = number(
        "SELECT COUNT(*) AS n FROM gold.main.returns",
        &["gold.main.returns"],
    );
    assert_eq!(value(&pool, &orders, &context), Ok(2), "not needed");
    assert_eq!(
        value(&pool, &returns, &context),
        Err(ExecutionError::SourceUnavailable)
    );
    assert_eq!(value(&pool, &orders, &context), Ok(2), "after a failure");
}

#[test]
fn exd_4_1b_a_worker_that_serves_two_publications_in_turn_keeps_no_name_of_the_first() {
    let declaration = declaration("names-turns", 1, 100);
    let directory = data_directory(&declaration);
    let (first, first_snapshot) = Lake::with_two_tables(&directory, "first");
    let (second, second_snapshot) = Lake::with_two_tables(&directory, "second");
    let (pool, _) = pool_of(declaration);
    let of_first = context(vec![
        first.table(ORDERS, first_snapshot),
        first.table(CUSTOMERS, first_snapshot),
    ]);
    let mut of_second = context(vec![second.table(ORDERS, second_snapshot)]);
    of_second.publication.id = "1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a".to_owned();
    let customers = "SELECT COUNT(*) AS n FROM gold.main.customers";
    assert_eq!(
        value(&pool, &number(customers, &[CUSTOMERS]), &of_first),
        Ok(1)
    );
    let unlisted = value(&pool, &number(customers, &[ORDERS]), &of_second);
    assert!(
        unlisted.is_err(),
        "a name of the first publication: {unlisted:?}"
    );
    let orders = number("SELECT COUNT(*) AS n FROM gold.main.orders", &[ORDERS]);
    assert_eq!(value(&pool, &orders, &of_second), Ok(2));
    let views = "SELECT count(*) AS n FROM duckdb_views() WHERE NOT internal";
    assert_eq!(value(&pool, &number(views, &[ORDERS]), &of_second), Ok(1));
    assert_eq!(value(&pool, &number(views, &[ORDERS]), &of_first), Ok(2));
    let nothing = context(Vec::new());
    let alone = value(&pool, &number(HELD, &[]), &nothing).unwrap();
    assert_eq!(alone, 1, "only the working database, and no view");
}

#[test]
fn exd_4_1b_a_replaced_worker_creates_the_names_again() {
    let declaration = declaration("names-replaced", 1, 1);
    let (lake, snapshot) = Lake::with_two_tables(&data_directory(&declaration), "gold");
    let (pool, _) = pool_of(declaration);
    let context = context(vec![lake.table(ORDERS, snapshot)]);
    let orders = number("SELECT COUNT(*) AS n FROM gold.main.orders", &[ORDERS]);
    for _ in 0..3 {
        assert_eq!(value(&pool, &orders, &context), Ok(2));
    }
}

#[test]
fn exd_4_6_each_period_of_a_table_has_a_version_of_its_own() {
    let declaration = declaration("names-periods", 1, 100);
    let (lake, first) = Lake::with_two_tables(&data_directory(&declaration), "gold");
    let later = lake.commit(&format!(
        "INSERT INTO lake.{} VALUES (3, 7, 3);",
        quoted(&physical(ORDERS))
    ));
    let (pool, _) = pool_of(declaration);
    let context = context(vec![lake.table(ORDERS, later)]);
    let count = |period: &str, version: &str| {
        let first = first.to_string();
        let plan = with_versions(
            "SELECT COUNT(*) AS n FROM gold.main.orders",
            &[(ORDERS, "2026-10-01", &first), (ORDERS, period, version)],
        );
        value(&pool, &plan, &context)
    };
    let mismatch = Err(ExecutionError::VersionMismatch);
    assert_eq!(count("2026-10-02", &later.to_string()), Ok(3));
    assert_eq!(count("2026-10-02", &(later + 1).to_string()), mismatch);
    for text in ["", "abc", "-1", "+1", "1.0", "0x1", " 1"] {
        assert_eq!(count("2026-10-02", text), mismatch, "{text:?}");
    }
    assert_eq!(count("*", &later.to_string()), Ok(3));
    assert_eq!(
        count("*", &first.to_string()),
        mismatch,
        "not the data_token"
    );
}

#[test]
fn exd_4_6_a_summary_whose_versions_are_those_of_its_base_table_is_read() {
    let declaration = declaration("names-summary", 1, 100);
    let (lake, first) = Lake::with_two_tables(&data_directory(&declaration), "gold");
    let summary = "gold.main.orders_by_month";
    let later = lake.commit(&format!(
        "CREATE TABLE lake.{} AS SELECT '2026-10' AS month, CAST(3 AS BIGINT) AS amount;",
        quoted(&physical(summary))
    ));
    let (pool, _) = pool_of(declaration);
    let context = context(vec![lake.table(summary, later)]);
    let base = first.to_string();
    let plan = with_versions(
        "SELECT amount AS n FROM gold.main.orders_by_month",
        &[
            (summary, "2026-10-05", &base),
            (summary, "2026-10-20", &base),
        ],
    );
    assert_eq!(value(&pool, &plan, &context), Ok(3));
}

#[test]
fn exd_4_1b_no_request_depends_on_an_earlier_one_whatever_the_parts_of_its_names() {
    const TWO_PARTS: &str = "gold.orders";
    const ITEMS: &str = "silver.items";
    let declaration = declaration("names-parts", 1, 1000);
    let (lake, _) = Lake::with_two_tables(&data_directory(&declaration), "gold");
    let snapshot = lake.commit(&format!(
        "CREATE TABLE lake.{} AS SELECT 1 AS id; CREATE TABLE lake.{} AS SELECT 1 AS id;",
        quoted(&physical(TWO_PARTS)),
        quoted(&physical(ITEMS)),
    ));
    let (pool, _) = pool_of(declaration);
    let version = snapshot.to_string();
    let request = |relations: &str, sources: &[&str]| {
        let versions: Vec<_> = sources
            .iter()
            .map(|source| (*source, "*", version.as_str()))
            .collect();
        with_versions(&format!("SELECT COUNT(*) AS n FROM {relations}"), &versions)
    };
    let requests = [
        request(TWO_PARTS, &[TWO_PARTS]),
        request(ORDERS, &[ORDERS]),
        request(ITEMS, &[ITEMS]),
        request("gold.main.orders, silver.items", &[ORDERS, ITEMS]),
        request("gold.orders, silver.items", &[TWO_PARTS, ITEMS]),
    ];
    let mut publications = 0_u32;
    // Another publication detaches everything, so its first request finds nothing attached.
    let mut fresh = || {
        publications += 1;
        let names = [TWO_PARTS, ORDERS, ITEMS];
        let mut context = context(names.map(|name| lake.table(name, snapshot)).to_vec());
        context.publication.id = format!("{publications:032x}");
        context
    };
    let alone: Vec<_> = requests
        .iter()
        .map(|request| value(&pool, request, &fresh()))
        .collect();
    assert_eq!(alone, [Ok(1), Ok(2), Ok(1), Ok(2), Ok(1)]);
    for earlier in &requests {
        for (request, expected) in requests.iter().zip(&alone) {
            let context = fresh();
            value(&pool, earlier, &context).unwrap();
            let after = value(&pool, request, &context);
            assert_eq!(after, *expected, "{} after {}", request.sql, earlier.sql);
        }
    }
}
