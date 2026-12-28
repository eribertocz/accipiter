//! What the runs of the upgrade test publish, as Mergus would (TST-3.5): a local `DuckLake`
//! catalog with the data of the Menura conformance model, and one publication over it.

use std::path::{Path, PathBuf};

use accipiter_executor_duckdb::fixtures::write_ducklake;
use serde_json::{Value, json};

/// The data source of the plans of the conformance model (EXD-4.1).
pub const DATA_SOURCE: &str = "conformance:catalog";

/// The tables of the model, by their `name`.
const ORDERS: &str = "shop.orders";
const CUSTOMERS: &str = "shop.customers";

/// The `manifest_id` of the publication of a run.
pub const PUBLICATION: &str = "1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a";

/// The lake of a run.
pub struct Lake {
    metadata: PathBuf,
    /// The snapshot that holds its tables, which the publication pins.
    snapshot: u64,
}

/// The physical name of the table `name`, as Mergus writes it (MG-REQ-1201.2).
fn physical(name: &str) -> String {
    format!("{name}__4f6c20f8")
}

impl Lake {
    /// The lake in the directory `root`, with the data of the conformance model in `model`.
    /// It is written here, before a replica opens it.
    pub fn create(root: &Path, model: &Path) -> Self {
        let directory = root.join("lake");
        let (data, extensions) = (directory.join("files"), directory.join("extensions"));
        for path in [&data, &extensions] {
            std::fs::create_dir_all(path).unwrap();
        }
        let metadata = directory.join("conformance.ducklake");
        let (orders, customers) = (physical(ORDERS), physical(CUSTOMERS));
        let rows = std::fs::read_to_string(model.join("data.sql")).unwrap();
        let script = format!(
            "USE lake;\n{rows}\nCREATE TABLE main.\"{orders}\" AS FROM {ORDERS};\n\
             CREATE TABLE main.\"{customers}\" AS FROM {CUSTOMERS};\n\
             DROP TABLE {ORDERS};\nDROP TABLE {CUSTOMERS};\nUSE memory;"
        );
        let snapshot = write_ducklake(&metadata, Some(&data), &extensions, &script).unwrap();
        Self { metadata, snapshot }
    }

    /// The manifest of the publication, derived from the Mergus example `example`, whose tables it
    /// replaces with those of the lake. The example sets `readable_until` in the past, and past it
    /// no table is read (EXD-4.7).
    pub fn manifest(&self, example: &[u8]) -> Value {
        let mut manifest: Value = serde_json::from_slice(example).unwrap();
        let snapshot = self.snapshot.to_string();
        let location = format!("ducklake:{}", self.metadata.to_string_lossy());
        let table = |name: &str| {
            json!({
                "name": name, "physical": physical(name), "level": "A",
                "engine": "ducklake", "location": location, "encrypted": false,
                "data_version": snapshot, "data_token": snapshot, "live": false,
                "freshness": {}, "pin": {"kind": "ducklake_snapshot", "snapshot_id": snapshot},
                "quality": {"status": "passed", "passed": 0, "warned": 0, "failed": 0},
                "health": {"status": "healthy"}
            })
        };
        manifest["manifest_id"] = json!(PUBLICATION);
        manifest["state_document_id"]["snapshot"] = json!(format!("state-{snapshot}"));
        manifest["readable_until"] = json!("2999-12-31T00:00:00.000Z");
        manifest["catalogs"] =
            json!([{"engine": "ducklake", "location": location, "snapshot_id": snapshot}]);
        manifest["tables"] = json!([table(ORDERS), table(CUSTOMERS)]);
        manifest
    }

    /// The key and the content of the catalog state of the publication: that of the conformance
    /// model in `model`, with the snapshot that holds its tables (EXD-4.6).
    pub fn state(&self, model: &Path) -> (String, Vec<u8>) {
        let name = format!("state-{}", self.snapshot);
        let document = std::fs::read(model.join("catalog-state.json")).unwrap();
        let mut state: Value = serde_json::from_slice(&document).unwrap();
        state["document_id"]["snapshot"] = json!(name);
        let version = json!({"origin": DATA_SOURCE, "snapshot": self.snapshot.to_string()});
        for relation in state["relations"].as_array_mut().unwrap() {
            if relation["source"] == ORDERS {
                for period in relation["partitions"]["versions"].as_array_mut().unwrap() {
                    period["version"] = version.clone();
                }
            } else {
                relation["version"] = version.clone();
            }
        }
        let key = format!("ducklake%3Aprod/state/{name}.json");
        (key, serde_json::to_vec(&state).unwrap())
    }
}
