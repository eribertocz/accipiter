//! The data, the model and the publication of the load test, generated from fixed parameters
//! (ENG-7.2). The manifest is the Mergus example `with_pii.json` whose table is replaced by the
//! generated one (TST-3.5).

use std::fs;
use std::path::{Path, PathBuf};

use accipiter_executor_duckdb::fixtures::write_ducklake;
use accipiter_ports::{Clock as _, SystemClock};
use serde_json::{Value, json};

use super::LoadError;
use super::issuer::ROLE;

/// The data source of the plans of the model: the origin of its catalog documents (EXD-4.1).
pub const DATA_SOURCE: &str = "load";
/// The Mergus environment.
pub const ENVIRONMENT: &str = "prod";
/// The metric of every question.
pub const METRIC: &str = "total_amount";
/// The rows of the table: a query over them takes some tens of milliseconds of one thread.
pub const ROWS: u32 = 4_000_000;

/// The logical name of the table, and its name in the catalog, as Mergus gives it (EXD-4.1b).
const TABLE: &str = "gold.orders";
const PHYSICAL: &str = "gold.orders__4f6c20f8";
/// The publication.
const MANIFEST: &str = "5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d5d";

/// The model document, in YAML: one dataset and one metric.
#[must_use]
pub fn model() -> String {
    let expression =
        |text: &str| format!("{{dialects: [{{dialect: ANSI_SQL, expression: '{text}'}}]}}");
    let field = |name: &str| {
        format!(
            "          - name: {name}\n            expression: {}\n",
            expression(name)
        )
    };
    let extension = |indent: &str, data: &str| {
        format!(
            "{indent}custom_extensions:\n{indent}  - vendor_name: COMMON\n{indent}    data: '{data}'\n"
        )
    };
    [
        "version: \"0.1.1\"\nsemantic_model:\n  - name: load\n".to_owned(),
        extension("    ", &format!(r#"{{"namespace": "menura", "version": 1, "security_context": {{"roles": ["{ROLE}"], "attributes": []}}}}"#)),
        format!("    datasets:\n      - name: orders\n        source: {TABLE}\n        primary_key: [order_id]\n        fields:\n"),
        field("order_id"),
        field("amount"),
        extension("        ", &format!(r#"{{"namespace": "menura", "version": 1, "access": {{"mode": "roles", "roles": ["{ROLE}"]}}}}"#)),
        format!("    metrics:\n      - name: {METRIC}\n        expression: {}\n", expression("SUM(orders.amount)")),
    ]
    .concat()
}

/// The body of the question number `number`: each one filters by another amount, so no two of
/// them are the same query.
#[must_use]
pub fn question(number: u32) -> String {
    json!({
        "contract": "accipiter.request", "contract_version": "1.0.0",
        "query": {
            "metrics": [{"metric": METRIC, "alias": METRIC}],
            "filter": format!("orders.amount > {number}"),
        },
        "result_format": "json",
    })
    .to_string()
}

/// Publishes the generated data under `directory`, from the Mergus example `example`, and returns
/// the root of the Mergus catalog.
///
/// # Errors
///
/// [`LoadError`] when a file cannot be written or the engine refuses the data.
pub fn publish(directory: &Path, example: &Path) -> Result<PathBuf, LoadError> {
    let failed = |error| LoadError::new("publish the data", error);
    let lake = directory.join("lake");
    let extensions = directory.join("extensions");
    for path in [&lake, &extensions] {
        fs::create_dir_all(path).map_err(failed)?;
    }
    let metadata = lake.join("load.ducklake");
    let snapshot = write_ducklake(&metadata, Some(&lake.join("files")), &extensions, &data())
        .map_err(|error| LoadError::new("write the data", error.0))?;
    let example = fs::read(example)
        .map_err(|error| LoadError::new("read the Mergus example (run `just upstream`)", error))?;
    let location = format!("ducklake:{}", metadata.to_string_lossy().replace('\\', "/"));
    let manifest = manifest(&example, &location, snapshot)?;
    let catalog = directory.join("catalog");
    let state = format!("ducklake%3Aprod/state/state-{snapshot}.json");
    let moved_at = SystemClock::new().now_utc().rfc3339_microseconds();
    for (name, document) in [
        ("ducklake%3Aprod/schema/42.json", catalog_schema()),
        (state.as_str(), catalog_state(snapshot)),
        (&format!("manifests/{MANIFEST}.json"), manifest),
        (
            &format!("envs/{ENVIRONMENT}/latest"),
            json!({"manifest_id": MANIFEST, "moved_at": moved_at}),
        ),
    ] {
        let file = catalog.join(name);
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent).map_err(failed)?;
        }
        fs::write(file, document.to_string()).map_err(failed)?;
    }
    Ok(catalog)
}

/// The statements that write the table.
fn data() -> String {
    format!(
        "USE lake;\nCREATE TABLE main.\"{PHYSICAL}\" (order_id INTEGER NOT NULL, amount INTEGER \
         NOT NULL);\nINSERT INTO main.\"{PHYSICAL}\" SELECT n, (n * 7919) % 10007 FROM \
         range({ROWS}) AS rows(n);\nUSE memory;"
    )
}

/// The catalog schema of the table (Menura `catalog_schema`).
fn catalog_schema() -> Value {
    let column = |name: &str| {
        json!({"name": name, "physical_type": "INTEGER", "nullable": false,
               "logical_type": {"kind": "integer", "bits": 32, "signed": true}})
    };
    json!({
        "contract": "menura.catalog_schema", "contract_version": "1.1.0",
        "document_id": {"origin": DATA_SOURCE, "snapshot": "1"},
        "engine": {"name": "duckdb", "version": "2.0.0"},
        "relations": [{"source": TABLE, "columns": [column("order_id"), column("amount")]}],
    })
}

/// The catalog state of the table at `snapshot` (Menura `catalog_state`).
fn catalog_state(snapshot: u64) -> Value {
    json!({
        "contract": "menura.catalog_state", "contract_version": "1.1.0",
        "document_id": {"origin": DATA_SOURCE, "snapshot": format!("state-{snapshot}")},
        "schema_document_id": {"origin": DATA_SOURCE, "snapshot": "1"},
        "relations": [{"source": TABLE, "row_count_estimate": ROWS,
                       "version": {"origin": DATA_SOURCE, "snapshot": snapshot.to_string()}}],
    })
}

/// The manifest: the example `example` over the table of the catalog `location` at `snapshot`.
fn manifest(example: &[u8], location: &str, snapshot: u64) -> Result<Value, LoadError> {
    let mut manifest: Value = serde_json::from_slice(example)
        .map_err(|error| LoadError::new("read the Mergus example", error))?;
    let snapshot = snapshot.to_string();
    let changes = [
        ("/manifest_id", json!(MANIFEST)),
        (
            "/state_document_id/snapshot",
            json!(format!("state-{snapshot}")),
        ),
        ("/readable_until", json!("2999-12-31T00:00:00.000Z")),
        (
            "/catalogs",
            json!([{"engine": "ducklake", "location": location, "snapshot_id": snapshot}]),
        ),
        ("/tables", json!([table(location, &snapshot)])),
    ];
    for (member, value) in changes {
        let place = manifest.pointer_mut(member);
        *place.ok_or_else(|| LoadError::new("the Mergus example has no", member))? = value;
    }
    Ok(manifest)
}

/// The table of the manifest.
fn table(location: &str, snapshot: &str) -> Value {
    json!({
        "name": TABLE, "physical": PHYSICAL, "level": "A",
        "engine": "ducklake", "location": location, "encrypted": false,
        "data_version": snapshot, "data_token": snapshot, "live": false, "freshness": {},
        "pin": {"kind": "ducklake_snapshot", "snapshot_id": snapshot},
        "quality": {"status": "passed", "passed": 0, "warned": 0, "failed": 0},
        "health": {"status": "healthy"},
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tst_2_10a_the_model_and_the_questions_are_the_same_in_every_run() {
        assert_eq!(model(), model());
        assert_eq!(question(3), question(3));
        assert_ne!(question(3), question(4));
    }
}
