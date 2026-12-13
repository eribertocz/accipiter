//! What a run publishes, as Mergus would: the snapshots of its `DuckLake` catalog, whose every
//! row names its publication, the manifests derived from the examples Mergus publishes and the
//! catalog documents of the Menura conformance models (TST-3.5).

use std::fs;

use accipiter_executor_duckdb::fixtures::write_ducklake;
use serde_json::{Value, json};

use super::upstream::Inputs;

/// The data source of the plans of the model, the database the `DuckLake` catalog is attached
/// as (EXD-4.1).
pub(super) const DATA_SOURCE: &str = "conformance:catalog";
/// The description of the conformance model, which each run replaces with its own, so that
/// each run registers a model version of its own (ADM-3.2).
const MODEL_DESCRIPTION: &str =
    "description: Catalog state with a period without rows that is not listed";

impl Inputs {
    /// Commits a snapshot of the lake whose every row names `id`, and returns it. The first
    /// commit creates the model's data.
    pub(super) fn commit(&self, id: &str) -> u64 {
        let create = if self.lake.metadata.exists() {
            String::new()
        } else {
            fs::read_to_string(self.model.join("data.sql")).unwrap()
        };
        let script = format!(
            "USE lake;\n{create}\nUPDATE shop.orders SET status = '{id}';\n\
             UPDATE shop.customers SET region = '{id}';\nUSE memory;"
        );
        write_ducklake(
            &self.lake.metadata,
            Some(&self.lake.data),
            &self.lake.extensions,
            &script,
        )
        .unwrap()
    }

    /// The model's text under a description that names `run`.
    pub(super) fn model_text(&self, run: &str) -> String {
        let model = fs::read_to_string(self.model.join("model.yaml")).unwrap();
        model.replacen(
            MODEL_DESCRIPTION,
            &format!("description: The model of the consistency run {run}"),
            1,
        )
    }

    /// The manifest `id`, derived from the Mergus example `valid/first_manifest.json`, over the
    /// two `DuckLake` tables of the lake at `snapshot`, whose `data_token` is `snapshot`.
    pub(super) fn manifest(&self, id: &str, snapshot: u64) -> Value {
        let mut manifest: Value = serde_json::from_slice(&self.example).unwrap();
        let snapshot = snapshot.to_string();
        let location = format!("ducklake:{}", self.lake.metadata.to_string_lossy());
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

    /// The manifest `id` that fails its contract: the Mergus example
    /// `invalid/missing_hash.json` under that `manifest_id`.
    pub(super) fn invalid_manifest(&self, id: &str) -> Value {
        let mut manifest: Value = serde_json::from_slice(&self.invalid).unwrap();
        manifest["manifest_id"] = json!(id);
        manifest
    }

    /// The catalog schema of the model and its catalog state with one version per relation,
    /// `snapshot`, named `state-<snapshot>`, so that the version guarantee of the plan holds
    /// (EXD-4.6).
    pub(super) fn documents(&self, snapshot: u64) -> (Vec<u8>, Vec<u8>) {
        let schema = fs::read(self.model.join("catalog-schema.json")).unwrap();
        let mut state: Value =
            serde_json::from_slice(&fs::read(self.model.join("catalog-state.json")).unwrap())
                .unwrap();
        state["document_id"]["snapshot"] = json!(format!("state-{snapshot}"));
        for relation in state["relations"].as_array_mut().unwrap() {
            let relation = relation.as_object_mut().unwrap();
            relation.remove("partitions");
            relation.insert(
                "version".to_owned(),
                json!({"origin": DATA_SOURCE, "snapshot": snapshot.to_string()}),
            );
        }
        (schema, serde_json::to_vec(&state).unwrap())
    }

    /// The catalog schema and state of `cat-state-other-schema-001`.
    pub(super) fn other_documents(&self) -> (Vec<u8>, Vec<u8>) {
        (
            fs::read(self.other.join("catalog-schema.json")).unwrap(),
            fs::read(self.other.join("catalog-state.json")).unwrap(),
        )
    }
}
