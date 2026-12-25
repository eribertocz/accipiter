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

/// The tables of the model, by their `name`.
const ORDERS: &str = "shop.orders";
const CUSTOMERS: &str = "shop.customers";

/// The physical name of a table with the orders whose status is not of the type that the model
/// gives it, which no publication of a case names unless it says so.
pub(super) const ORDERS_OF_ANOTHER_TYPE: &str = "shop.orders__9e107d9d";

/// The `physical` Mergus gives the table `name`: `<name>__<8 hexadecimal digits>`, stored as one
/// identifier with its dots (MG-REQ-1201.2, TST-3.5).
fn physical(name: &str) -> String {
    format!("{name}__4f6c20f8")
}

/// The snapshots in which the parts of a publication at `snapshot` last changed, in the order
/// [`Inputs::commit`] writes them: the orders of 2026-09, those of 2026-11, and the customers.
const fn changed_at(snapshot: u64) -> [u64; 3] {
    [snapshot - 2, snapshot - 1, snapshot]
}

impl Inputs {
    /// Commits the snapshots of the lake that give every row the name `id`, one per period of the
    /// orders and one for the customers, and returns the last. The first commit creates the
    /// model's data, stored as Mergus stores it.
    pub(super) fn commit(&self, id: &str) -> u64 {
        let (orders, customers) = (physical(ORDERS), physical(CUSTOMERS));
        let create = if self.lake.metadata.exists() {
            String::new()
        } else {
            let data = fs::read_to_string(self.model.join("data.sql")).unwrap();
            format!(
                "{data}\nCREATE TABLE main.\"{orders}\" AS FROM {ORDERS};\n\
                 CREATE TABLE main.\"{customers}\" AS FROM {CUSTOMERS};\n\
                 CREATE TABLE main.\"{ORDERS_OF_ANOTHER_TYPE}\" AS\n\
                 SELECT * REPLACE (order_id AS status) FROM {ORDERS};\n\
                 DROP TABLE {ORDERS};\nDROP TABLE {CUSTOMERS};"
            )
        };
        let script = format!(
            "USE lake;\n{create}\n\
             UPDATE main.\"{orders}\" SET status = '{id}' WHERE order_date < DATE '2026-10-01';\n\
             UPDATE main.\"{orders}\" SET status = '{id}' WHERE order_date >= DATE '2026-10-01';\n\
             UPDATE main.\"{customers}\" SET region = '{id}';\nUSE memory;"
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
    /// two `DuckLake` tables of the lake at `snapshot`, whose `data_token` is the snapshot in which
    /// each last changed.
    pub(super) fn manifest(&self, id: &str, snapshot: u64) -> Value {
        let mut manifest: Value = serde_json::from_slice(&self.example).unwrap();
        let [_, orders, customers] = changed_at(snapshot);
        let snapshot = snapshot.to_string();
        let location = format!("ducklake:{}", self.lake.metadata.to_string_lossy());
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
        manifest["tables"] = json!([table(ORDERS, orders), table(CUSTOMERS, customers)]);
        manifest
    }

    /// The manifest `id` that fails its contract: the Mergus example
    /// `invalid/missing_hash.json` under that `manifest_id`.
    pub(super) fn invalid_manifest(&self, id: &str) -> Value {
        let mut manifest: Value = serde_json::from_slice(&self.invalid).unwrap();
        manifest["manifest_id"] = json!(id);
        manifest
    }

    /// The catalog schema of the model and its catalog state, named `state-<snapshot>`, with the
    /// snapshot in which each period of the orders and the customers last changed, so that the
    /// version guarantee of the plan holds (EXD-4.6).
    pub(super) fn documents(&self, snapshot: u64) -> (Vec<u8>, Vec<u8>) {
        let schema = fs::read(self.model.join("catalog-schema.json")).unwrap();
        let mut state: Value =
            serde_json::from_slice(&fs::read(self.model.join("catalog-state.json")).unwrap())
                .unwrap();
        state["document_id"]["snapshot"] = json!(format!("state-{snapshot}"));
        let version =
            |snapshot: u64| json!({"origin": DATA_SOURCE, "snapshot": snapshot.to_string()});
        let [september, november, customers] = changed_at(snapshot);
        for relation in state["relations"].as_array_mut().unwrap() {
            if relation["source"] == ORDERS {
                relation["partitions"]["versions"] = json!([
                    {"period": "2026-09", "version": version(september)},
                    {"period": "2026-11", "version": version(november)},
                ]);
            } else {
                relation["version"] = version(customers);
            }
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
