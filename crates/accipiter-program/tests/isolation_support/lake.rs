//! The data and the publication of the isolation model, created by the test as the consistency
//! suite creates them (TST-2.8a): a local `DuckLake` catalog that holds the data of
//! `conformance/fixtures/data/isolation/`, the catalog documents of that data, and the manifest
//! derived from the Mergus example `with_pii.json`, whose two tables it replaces with the two
//! `DuckLake` tables of the test (TST-3.5). Nothing of the publication is committed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use accipiter_executor_duckdb::fixtures::write_ducklake;
use accipiter_ports::{Clock, ManifestId, ObjectKey, ReadOnlyStore, StoreError, SystemClock};
use accipiter_session::{AdoptionList, MergusEnvironment, Publications, read_manifest};
use accipiter_storage::places::Place;
use serde_json::{Value, json};

use crate::session_pin_support::block_on;

/// The data source of the plans of the model: the origin of its catalog documents, the database
/// the `DuckLake` catalog is attached as (EXD-4.1).
pub const DATA_SOURCE: &str = "conformance:catalog";

/// The Mergus environment of the test.
pub const ENVIRONMENT: &str = "prod";

/// The publication of the test.
pub const MANIFEST: &str = "3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c";

/// The two tables of the publication: the logical name, the relation and its columns, each with
/// its logical type and its physical type. They keep the names of the first two tables of the
/// Mergus example.
const TABLES: [Table; 2] = [
    (
        "orders",
        "gold.orders",
        &[
            ("order_id", "INTEGER"),
            ("region", "VARCHAR"),
            ("amount", "INTEGER"),
        ],
    ),
    (
        "stock",
        "public.stock",
        &[("item_id", "INTEGER"), ("quantity", "INTEGER")],
    ),
];

/// A table of the publication: its logical name, its relation and its columns, each with its
/// name and its physical type.
type Table = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

/// The Mergus catalog of the test, in memory: what Mergus publishes, read only by Accipiter.
#[derive(Clone, Default)]
pub struct MemoryCatalog(Arc<Mutex<BTreeMap<String, Vec<u8>>>>);

impl MemoryCatalog {
    fn put(&self, key: &str, bytes: Vec<u8>) {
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
}

/// The list of adoptions of the test, over its durable place and its catalog.
pub type Adoptions = AdoptionList<&'static Place, MemoryCatalog>;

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

/// The logical type of the physical type `physical`.
fn logical_type(physical: &str) -> Value {
    if physical == "VARCHAR" {
        json!({"kind": "text"})
    } else {
        json!({"kind": "integer", "bits": 32, "signed": true})
    }
}

/// The catalog schema of the data of the test (Menura `catalog_schema`).
fn catalog_schema() -> Vec<u8> {
    let relations: Vec<Value> = TABLES
        .iter()
        .map(|(_, source, columns)| {
            let columns: Vec<Value> = columns
                .iter()
                .map(|(name, physical)| {
                    json!({"name": name, "logical_type": logical_type(physical),
                           "physical_type": physical, "nullable": false})
                })
                .collect();
            json!({"source": source, "columns": columns})
        })
        .collect();
    serde_json::to_vec(&json!({
        "contract": "menura.catalog_schema", "contract_version": "1.1.0",
        "document_id": {"origin": DATA_SOURCE, "snapshot": "1"},
        "engine": {"name": "duckdb", "version": "2.0.0"},
        "relations": relations,
    }))
    .unwrap()
}

/// The catalog state of the data at `snapshot`, one version per relation (Menura
/// `catalog_state`), so that the version guarantee of the plan holds (EXD-4.6).
fn catalog_state(snapshot: u64) -> Vec<u8> {
    let relations: Vec<Value> = TABLES
        .iter()
        .map(|(_, source, _)| {
            json!({"source": source, "row_count_estimate": 3,
                   "version": {"origin": DATA_SOURCE, "snapshot": snapshot.to_string()}})
        })
        .collect();
    serde_json::to_vec(&json!({
        "contract": "menura.catalog_state", "contract_version": "1.1.0",
        "document_id": {"origin": DATA_SOURCE, "snapshot": format!("state-{snapshot}")},
        "schema_document_id": {"origin": DATA_SOURCE, "snapshot": "1"},
        "relations": relations,
    }))
    .unwrap()
}

/// The manifest derived from the Mergus example `example`, over the two tables of `lake` at
/// `snapshot`.
fn manifest(example: &[u8], lake: &Lake, snapshot: u64) -> Value {
    let mut manifest: Value = serde_json::from_slice(example).unwrap();
    let snapshot = snapshot.to_string();
    let location = lake.location();
    let tables: Vec<Value> = TABLES
        .iter()
        .map(|(name, physical, _)| {
            json!({
                "name": name, "physical": physical, "level": "A",
                "engine": "ducklake", "location": location, "encrypted": false,
                "data_version": snapshot, "data_token": snapshot, "live": false,
                "freshness": {}, "pin": {"kind": "ducklake_snapshot", "snapshot_id": snapshot},
                "quality": {"status": "passed", "passed": 0, "warned": 0, "failed": 0},
                "health": {"status": "healthy"}
            })
        })
        .collect();
    manifest["manifest_id"] = json!(MANIFEST);
    manifest["state_document_id"]["snapshot"] = json!(format!("state-{snapshot}"));
    manifest["readable_until"] = json!("2999-12-31T00:00:00.000Z");
    manifest["catalogs"] =
        json!([{"engine": "ducklake", "location": location, "snapshot_id": snapshot}]);
    manifest["tables"] = json!(tables);
    manifest
}

/// The lake of the test under `root`, holding `data`, published as [`MANIFEST`] from the Mergus
/// example `example` and adopted: the catalog, the list of adoptions and the publications.
pub fn publish_and_adopt(
    root: &Path,
    durable: &'static Place,
    data: &str,
    example: &[u8],
) -> (Arc<Adoptions>, Arc<Publications>) {
    let lake_directory = crate::session_pin_support::new_directory(root, "lake");
    let lake = Lake {
        metadata: lake_directory.join("conformance.ducklake"),
        data: lake_directory.join("files"),
        extensions: crate::session_pin_support::new_directory(root, "fixture-extensions"),
    };
    let snapshot = lake.commit(&format!("USE lake;\n{data}\nUSE memory;"));
    let catalog = MemoryCatalog::default();
    catalog.put("ducklake%3Aprod/schema/42.json", catalog_schema());
    catalog.put(
        &format!("ducklake%3Aprod/state/state-{snapshot}.json"),
        catalog_state(snapshot),
    );
    let manifest = manifest(example, &lake, snapshot);
    catalog.put(
        &format!("manifests/{MANIFEST}.json"),
        serde_json::to_vec(&manifest).unwrap(),
    );
    let environment = MergusEnvironment::new(ENVIRONMENT).unwrap();
    let adoptions = Arc::new(AdoptionList::new(durable, catalog.clone(), environment));
    let publications = Arc::new(Publications::new());
    let publication =
        block_on(read_manifest(&catalog, &ManifestId::new(MANIFEST).unwrap())).unwrap();
    let at = SystemClock::new().now_utc();
    block_on(adoptions.record(&publication, at)).unwrap();
    publications.adopt(publication, at);
    (adoptions, publications)
}
