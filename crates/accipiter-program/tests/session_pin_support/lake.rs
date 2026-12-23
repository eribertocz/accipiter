//! The `DuckLake` catalog of the test, and the documents that publish it at a snapshot: the catalog
//! state of the model and the manifest (TST-3.5).

use std::fs;
use std::path::{Path, PathBuf};

use accipiter_executor_duckdb::fixtures::write_ducklake;
use serde_json::{Value, json};

use crate::DATA_SOURCE;

/// The `DuckLake` catalog of the test: its metadata file, its data and the directory of the
/// embedded extension the fixture loads.
pub struct Lake {
    pub metadata: PathBuf,
    pub data: PathBuf,
    pub extensions: PathBuf,
}

impl Lake {
    /// Commits `script` and returns the latest snapshot.
    pub fn commit(&self, script: &str) -> u64 {
        write_ducklake(&self.metadata, Some(&self.data), &self.extensions, script).unwrap()
    }

    pub fn location(&self) -> String {
        format!("ducklake:{}", self.metadata.to_string_lossy())
    }
}

/// The catalog state of the model with one version per relation, `snapshot`, named by its own
/// `document_id` snapshot `state-<snapshot>`.
pub fn catalog_state(model: &Path, snapshot: u64) -> Vec<u8> {
    let mut state: Value =
        serde_json::from_slice(&fs::read(model.join("catalog-state.json")).unwrap()).unwrap();
    state["document_id"]["snapshot"] = json!(format!("state-{snapshot}"));
    for relation in state["relations"].as_array_mut().unwrap() {
        let relation = relation.as_object_mut().unwrap();
        relation.remove("partitions");
        relation.insert(
            "version".to_owned(),
            json!({"origin": DATA_SOURCE, "snapshot": snapshot.to_string()}),
        );
    }
    serde_json::to_vec(&state).unwrap()
}

/// The manifest `id`, derived from the example `example`, over the two `DuckLake` tables of
/// `lake` at `snapshot`, whose `data_token` is `snapshot`.
pub fn manifest(example: &[u8], id: &str, lake: &Lake, snapshot: u64) -> Value {
    let mut manifest: Value = serde_json::from_slice(example).unwrap();
    let snapshot = snapshot.to_string();
    let location = lake.location();
    let table = |name: &str| {
        json!({
            "name": name, "physical": format!("shop.{name}"), "level": "A",
            "engine": "ducklake", "location": location, "encrypted": false,
            "data_version": snapshot, "data_token": snapshot, "live": false,
            "freshness": {}, "pin": {"kind": "ducklake_snapshot", "snapshot_id": snapshot},
            "quality": {"status": "passed", "passed": 0, "warned": 0, "failed": 0},
            "health": {"status": "healthy"}
        })
    };
    manifest["manifest_id"] = json!(id);
    manifest["state_document_id"]["snapshot"] = json!(format!("state-{snapshot}"));
    manifest["readable_until"] = json!("2999-12-31T00:00:00.000Z");
    manifest["catalogs"] =
        json!([{"engine": "ducklake", "location": location, "snapshot_id": snapshot}]);
    manifest["tables"] = json!([table("orders"), table("customers")]);
    manifest
}
