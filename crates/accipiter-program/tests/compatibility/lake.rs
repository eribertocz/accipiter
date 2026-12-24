//! What the runs of the coexistence test publish, as Mergus would (TST-3.5): a local `DuckLake`
//! catalog with the data of the Menura conformance model, and three publications over its
//! snapshots. Each one changes the orders, so the total of an answer says which publication it
//! read, and their versions, so the result cache can keep it (CCH-2.1).

use std::path::{Path, PathBuf};

use accipiter_executor_duckdb::fixtures::write_ducklake;
use serde_json::{Value, json};

/// The data source of the plans of the conformance model (EXD-4.1).
pub const DATA_SOURCE: &str = "conformance:catalog";

/// The tables of the model, by their `name`.
pub const ORDERS: &str = "shop.orders";
const CUSTOMERS: &str = "shop.customers";

/// One publication of the lake.
pub struct Publication {
    /// Its `manifest_id`.
    pub id: &'static str,
    /// The answer to the question of the test over it.
    pub total: i64,
    /// The snapshot of the lake it pins, in which its orders last changed.
    snapshot: u64,
}

/// The lake of a run, with its three publications in the order in which Mergus makes them.
pub struct Lake {
    metadata: PathBuf,
    /// The snapshot in which the customers last changed.
    customers_snapshot: u64,
    /// The publications.
    pub publications: [Publication; 3],
}

/// The physical name of the table `name`, as Mergus writes it (MG-REQ-1201.2).
fn physical(name: &str) -> String {
    format!("{name}__4f6c20f8")
}

impl Lake {
    /// The lake in the directory `root`, with the data of the conformance model in `model`.
    /// Every snapshot is written here, before a replica opens the lake.
    pub fn create(root: &Path, model: &Path) -> Self {
        let directory = root.join("lake");
        let (data, extensions) = (directory.join("files"), directory.join("extensions"));
        for path in [&data, &extensions] {
            std::fs::create_dir_all(path).unwrap();
        }
        let metadata = directory.join("conformance.ducklake");
        let commit = |statements: &str| {
            let script = format!("USE lake;\n{statements}\nUSE memory;");
            write_ducklake(&metadata, Some(&data), &extensions, &script).unwrap()
        };
        let (orders, customers) = (physical(ORDERS), physical(CUSTOMERS));
        let rows = std::fs::read_to_string(model.join("data.sql")).unwrap();
        let customers_snapshot = commit(&format!(
            "{rows}\nCREATE TABLE main.\"{orders}\" AS FROM {ORDERS};\n\
             CREATE TABLE main.\"{customers}\" AS FROM {CUSTOMERS};\n\
             DROP TABLE {ORDERS};\nDROP TABLE {CUSTOMERS};"
        ));
        let publication = |id, amount: i64| Publication {
            id,
            total: amount + 12,
            snapshot: commit(&format!(
                "UPDATE main.\"{orders}\" SET amount = CASE order_id WHEN 1 THEN {amount} \
                 ELSE amount END;"
            )),
        };
        let publications = [
            publication("1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a", 10),
            publication("2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b", 110),
            publication("3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c", 210),
        ];
        Self {
            metadata,
            customers_snapshot,
            publications,
        }
    }

    /// The manifest of `publication`, derived from the Mergus example `example`, whose tables it
    /// replaces with those of the lake. The example sets `readable_until` in the past, and past it
    /// no table is read (EXD-4.7).
    pub fn manifest(&self, example: &[u8], publication: &Publication) -> Value {
        let mut manifest: Value = serde_json::from_slice(example).unwrap();
        let snapshot = publication.snapshot.to_string();
        let location = format!("ducklake:{}", self.metadata.to_string_lossy());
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
        manifest["manifest_id"] = json!(publication.id);
        manifest["state_document_id"]["snapshot"] = json!(format!("state-{snapshot}"));
        manifest["readable_until"] = json!("2999-12-31T00:00:00.000Z");
        manifest["catalogs"] =
            json!([{"engine": "ducklake", "location": location, "snapshot_id": snapshot}]);
        manifest["tables"] = json!([
            table(ORDERS, publication.snapshot),
            table(CUSTOMERS, self.customers_snapshot)
        ]);
        manifest
    }

    /// The key and the content of the catalog state of `publication`: that of the conformance
    /// model in `model`, with the snapshots in which its tables last changed (EXD-4.6).
    pub fn state(&self, model: &Path, publication: &Publication) -> (String, Vec<u8>) {
        let name = format!("state-{}", publication.snapshot);
        let document = std::fs::read(model.join("catalog-state.json")).unwrap();
        let mut state: Value = serde_json::from_slice(&document).unwrap();
        state["document_id"]["snapshot"] = json!(name);
        let version =
            |snapshot: u64| json!({"origin": DATA_SOURCE, "snapshot": snapshot.to_string()});
        for relation in state["relations"].as_array_mut().unwrap() {
            if relation["source"] == ORDERS {
                for period in relation["partitions"]["versions"].as_array_mut().unwrap() {
                    period["version"] = version(publication.snapshot);
                }
            } else {
                relation["version"] = version(self.customers_snapshot);
            }
        }
        let key = format!("ducklake%3Aprod/state/{name}.json");
        (key, serde_json::to_vec(&state).unwrap())
    }
}
