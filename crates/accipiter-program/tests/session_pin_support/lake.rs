//! The `DuckLake` catalog of the test, and the documents that publish it at a snapshot: the catalog
//! state of the model and the manifest (TST-3.5).

use std::fs;
use std::path::{Path, PathBuf};

use accipiter_executor_duckdb::fixtures::write_ducklake;
use serde_json::{Value, json};

use crate::session_pin_support::physical;
use crate::{CUSTOMERS, DATA_SOURCE, ORDERS};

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

/// The snapshots a publication of the test stands on: the first one, which wrote the data of the
/// model, and its own, whose later rows are all of one more period, 2026-10.
#[derive(Clone, Copy)]
pub struct Snapshots {
    pub first: u64,
    pub own: u64,
}

/// The catalog state of the model at `snapshots`, named by its own `document_id` snapshot
/// `state-<own>`: the orders keep their `partitions`, whose periods changed in different
/// snapshots, and the customers have the version of the first one.
pub fn catalog_state(model: &Path, snapshots: Snapshots) -> Vec<u8> {
    let mut state: Value =
        serde_json::from_slice(&fs::read(model.join("catalog-state.json")).unwrap()).unwrap();
    let Snapshots { first, own } = snapshots;
    state["document_id"]["snapshot"] = json!(format!("state-{own}"));
    let version = |snapshot: u64| json!({"origin": DATA_SOURCE, "snapshot": snapshot.to_string()});
    let mut periods = vec![json!({"period": "2026-09", "version": version(first - 1)})];
    if own > first {
        periods.push(json!({"period": "2026-10", "version": version(own)}));
    }
    periods.push(json!({"period": "2026-11", "version": version(first)}));
    for relation in state["relations"].as_array_mut().unwrap() {
        if relation["source"] == ORDERS {
            relation["partitions"]["versions"] = json!(periods);
        } else {
            relation["version"] = version(first);
        }
    }
    serde_json::to_vec(&state).unwrap()
}

/// The manifest `id`, derived from the example `example`, over the two `DuckLake` tables of
/// `lake` at `snapshots`: the `data_token` of the orders is their latest snapshot, and that of the
/// customers the first one.
pub fn manifest(example: &[u8], id: &str, lake: &Lake, snapshots: Snapshots) -> Value {
    let mut manifest: Value = serde_json::from_slice(example).unwrap();
    let snapshot = snapshots.own.to_string();
    let location = lake.location();
    let table = |name: &str, token: u64| {
        json!({
            "name": name, "physical": physical(name), "level": "A",
            "engine": "ducklake", "location": location, "encrypted": false,
            "data_version": snapshot, "data_token": token.to_string(), "live": false,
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
    manifest["tables"] = json!([
        table(ORDERS, snapshots.own),
        table(CUSTOMERS, snapshots.first)
    ]);
    manifest
}
