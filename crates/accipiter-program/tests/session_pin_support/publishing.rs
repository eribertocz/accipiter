//! What Mergus publishes in the test of a pinned session: a local `DuckLake` lake, the catalog
//! documents of the model at a snapshot, and the manifests, in a catalog in memory.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use accipiter_executor_duckdb::fixtures::write_ducklake;
use accipiter_ports::{ObjectKey, ReadOnlyStore, StoreError};
use serde_json::{Value, json};

use crate::DATA_SOURCE;

/// The Mergus catalog of the test, in memory: what Mergus publishes, read only by Accipiter.
#[derive(Clone, Default)]
pub struct MemoryCatalog(Arc<Mutex<BTreeMap<String, Vec<u8>>>>);

impl MemoryCatalog {
    pub fn put(&self, key: &str, bytes: Vec<u8>) {
        self.0.lock().unwrap().insert(key.to_owned(), bytes);
    }
}

impl ReadOnlyStore for MemoryCatalog {
    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl std::future::Future<Output = Result<Option<Vec<u8>>, StoreError>> + Send {
        std::future::ready(Ok(self.0.lock().unwrap().get(key.as_str()).cloned()))
    }

    fn list(
        &self,
        prefix: &ObjectKey,
    ) -> impl std::future::Future<Output = Result<Vec<ObjectKey>, StoreError>> + Send {
        let folder = format!("{}/", prefix.as_str());
        let objects = self.0.lock().unwrap();
        let keys = objects.keys().filter(|key| key.starts_with(&folder));
        std::future::ready(Ok(keys.filter_map(|key| ObjectKey::new(key)).collect()))
    }
}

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

    fn location(&self) -> String {
        format!("ducklake:{}", self.metadata.to_string_lossy())
    }
}

/// The catalog state of the model with one version per relation, `snapshot`, named by its own
/// `document_id` snapshot `state-<snapshot>`.
fn catalog_state(model: &Path, snapshot: u64) -> Vec<u8> {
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
fn manifest(example: &[u8], id: &str, lake: &Lake, snapshot: u64) -> Value {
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

/// Publishes, as Mergus would, the manifest `id` over `lake` at `snapshot`, with the catalog
/// documents it names.
pub fn publish(catalog: &MemoryCatalog, inputs: &Inputs, id: &str, lake: &Lake, snapshot: u64) {
    let manifest = manifest(&inputs.example, id, lake, snapshot);
    let schema = fs::read(inputs.model.join("catalog-schema.json")).unwrap();
    catalog.put("ducklake%3Aprod/schema/42.json", schema);
    catalog.put(
        &format!("ducklake%3Aprod/state/state-{snapshot}.json"),
        catalog_state(&inputs.model, snapshot),
    );
    catalog.put(
        &format!("manifests/{id}.json"),
        serde_json::to_vec(&manifest).unwrap(),
    );
}

/// The upstream inputs of the test.
pub struct Inputs {
    pub model: PathBuf,
    pub example: Vec<u8>,
}
