//! The data and the publication of the isolation model, created by the test as the consistency
//! suite creates them (TST-2.8a): a local `DuckLake` catalog that holds the data of
//! `conformance/fixtures/data/isolation/`, the catalog documents of that data, and the manifest
//! derived from the Mergus example `with_pii.json`, whose tables it replaces with the
//! `DuckLake` tables of the test (TST-3.5). Nothing of the publication is committed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use accipiter_executor_duckdb::fixtures::{create_database, write_ducklake};
use accipiter_ports::{
    Clock, ManifestId, ObjectKey, ReadOnlyStore, StoreError, SystemClock, UtcTimestamp,
};
use accipiter_session::{AdoptionList, MergusEnvironment, Publications, read_manifest};
use accipiter_storage::places::Place;
use serde_json::{Value, json};

use crate::session_pin_support::{block_on, physical, store_as_mergus};

/// The data source of the plans of the model: the origin of its catalog documents, the database
/// the `DuckLake` catalog is attached as (EXD-4.1).
pub const DATA_SOURCE: &str = "conformance:catalog";

/// The Mergus environment of the test.
pub const ENVIRONMENT: &str = "prod";

/// The publication of the test.
pub const MANIFEST: &str = "3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c3c";

/// The model, the data and the published tables of a replica.
#[derive(Clone, Copy)]
pub struct Fixture {
    /// The directory of the model and of the data under `conformance/fixtures/`.
    pub name: &'static str,
    /// The relations of the model.
    pub relations: &'static [Relation],
    /// The fields searched by value, and the most distinct values of each.
    pub searched: (&'static [&'static str], u32),
    /// The requests one user can make a minute and at the same time.
    pub requests: (u64, u64),
}

/// A relation of the model and what the publication says of its table.
#[derive(Clone, Copy)]
pub struct Relation {
    /// The logical name of the table, as the model writes it (EXD-4.1).
    pub name: &'static str,
    /// Each column with its name and its physical type, followed by ` NULL` when it can be null.
    pub columns: &'static [(&'static str, &'static str)],
    /// How the table is published.
    pub published: Published,
}

/// How the manifest publishes a table.
#[derive(Clone, Copy)]
pub enum Published {
    /// Pinned to the snapshot, without freshness.
    Pinned,
    /// Pinned, with data of this many hours ago and this target.
    Fresh(i64, &'static str),
    /// Live: without a version.
    Live,
    /// Live, in a `DuckDB` file beside the lake that holds the same data (EXD-4.1a), and not in
    /// the catalog state, which states versions.
    LiveFile,
    /// Not in the manifest.
    Absent,
}

/// The fixture of the isolation tests.
pub const ISOLATION: Fixture = Fixture {
    name: "isolation",
    relations: &[
        Relation {
            name: "gold.orders",
            columns: &[
                ("order_id", "INTEGER"),
                ("region", "VARCHAR"),
                ("amount", "INTEGER"),
            ],
            published: Published::Pinned,
        },
        Relation {
            name: "public.stock",
            columns: &[("item_id", "INTEGER"), ("quantity", "INTEGER")],
            published: Published::Pinned,
        },
    ],
    searched: (&[], 100),
    requests: (60, 2),
};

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

/// The logical type of the `DuckDB` type `physical`.
fn logical_type(physical: &str) -> Value {
    let integer =
        |bits: u8, signed: bool| json!({"kind": "integer", "bits": bits, "signed": signed});
    let timestamp =
        |zoned: bool| json!({"kind": "timestamp", "precision": "us", "with_time_zone": zoned});
    match physical {
        "VARCHAR" => json!({"kind": "text"}),
        "BOOLEAN" => json!({"kind": "boolean"}),
        "TINYINT" => integer(8, true),
        "INTEGER" => integer(32, true),
        "BIGINT" => integer(64, true),
        "HUGEINT" => integer(128, true),
        "UBIGINT" => integer(64, false),
        "DECIMAL(18,3)" => json!({"kind": "decimal", "precision": 18, "scale": 3}),
        "FLOAT" => json!({"kind": "float", "bits": 32}),
        "DOUBLE" => json!({"kind": "float", "bits": 64}),
        "BLOB" => json!({"kind": "binary"}),
        "UUID" => json!({"kind": "uuid"}),
        "DATE" => json!({"kind": "date"}),
        "TIME" => json!({"kind": "time"}),
        "TIMESTAMP" => timestamp(false),
        "TIMESTAMP WITH TIME ZONE" => timestamp(true),
        other => panic!("no logical type for {other}"),
    }
}

/// The catalog schema of the data of the test (Menura `catalog_schema`).
pub fn catalog_schema(fixture: &Fixture) -> Vec<u8> {
    let relations: Vec<Value> = fixture
        .relations
        .iter()
        .map(|relation| {
            let columns: Vec<Value> = relation
                .columns
                .iter()
                .map(|(name, physical)| {
                    let (physical, nullable) = match physical.strip_suffix(" NULL") {
                        Some(physical) => (physical, true),
                        None => (*physical, false),
                    };
                    json!({"name": name, "logical_type": logical_type(physical),
                           "physical_type": physical, "nullable": nullable})
                })
                .collect();
            json!({"source": relation.name, "columns": columns})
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
pub fn catalog_state(fixture: &Fixture, snapshot: u64) -> Vec<u8> {
    let relations: Vec<Value> = fixture
        .relations
        .iter()
        .filter(|relation| !matches!(relation.published, Published::LiveFile))
        .map(|relation| {
            json!({"source": relation.name, "row_count_estimate": 3,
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

/// The file of the [`Published::LiveFile`] tables beside the lake at `location`.
fn live_file(location: &str) -> String {
    let metadata = location.strip_prefix("ducklake:").unwrap();
    format!("{metadata}.live.duckdb")
}

/// The table of the manifest for `relation`, whose file is that of `location` at `snapshot`;
/// `None` when it is not published.
fn table(relation: &Relation, location: &str, snapshot: &str) -> Option<Value> {
    let (live, freshness) = match relation.published {
        Published::Pinned => (false, json!({})),
        Published::Fresh(hours, fresh) => {
            let ago = i128::from(hours) * 3_600_000_000_000;
            let now = SystemClock::new().now_utc().unix_nanoseconds();
            let data_as_of = UtcTimestamp::from_unix_nanoseconds(now - ago);
            (
                false,
                json!({"data_as_of": data_as_of.rfc3339_microseconds(), "fresh": fresh}),
            )
        }
        Published::Live | Published::LiveFile => (true, json!({})),
        Published::Absent => return None,
    };
    let mut table = json!({
        "name": relation.name, "physical": physical(relation.name), "level": "A",
        "engine": "ducklake", "location": location, "encrypted": false,
        "live": live, "freshness": freshness,
        "quality": {"status": "passed", "passed": 0, "warned": 0, "failed": 0},
        "health": {"status": "healthy"}
    });
    if matches!(relation.published, Published::LiveFile) {
        table["engine"] = json!("duckdb");
        table["physical"] = json!(relation.name);
        table["location"] = json!(live_file(location));
    }
    if live {
        table["pin"] = json!({"kind": "live"});
    } else {
        table["data_version"] = json!(snapshot);
        table["data_token"] = json!(snapshot);
        table["pin"] = json!({"kind": "ducklake_snapshot", "snapshot_id": snapshot});
    }
    Some(table)
}

/// The manifest derived from the Mergus example `example`, over the tables of `lake` at
/// `snapshot`.
fn manifest(example: &[u8], fixture: &Fixture, lake: &Lake, snapshot: u64) -> Value {
    let mut manifest: Value = serde_json::from_slice(example).unwrap();
    let snapshot = snapshot.to_string();
    let location = lake.location();
    let tables: Vec<Value> = fixture
        .relations
        .iter()
        .filter_map(|relation| table(relation, &location, &snapshot))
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
/// example `example`: what Mergus writes for it in its catalog, by name.
fn published(root: &Path, fixture: &Fixture, data: &str, example: &[u8]) -> [(String, Vec<u8>); 3] {
    let lake_directory = crate::session_pin_support::new_directory(root, "lake");
    let lake = Lake {
        metadata: lake_directory.join("conformance.ducklake"),
        data: lake_directory.join("files"),
        extensions: crate::session_pin_support::new_directory(root, "fixture-extensions"),
    };
    let is_live_file = |table: &Relation| matches!(table.published, Published::LiveFile);
    if fixture.relations.iter().any(is_live_file) {
        create_database(Path::new(&live_file(&lake.location())), &[], data).unwrap();
    }
    let names: Vec<&str> = fixture.relations.iter().map(|table| table.name).collect();
    let stored = store_as_mergus(&names);
    let snapshot = lake.commit(&format!("USE lake;\n{data}\n{stored}USE memory;"));
    let manifest = manifest(example, fixture, &lake, snapshot);
    [
        (
            "ducklake%3Aprod/schema/42.json".to_owned(),
            catalog_schema(fixture),
        ),
        (
            format!("ducklake%3Aprod/state/state-{snapshot}.json"),
            catalog_state(fixture, snapshot),
        ),
        (
            format!("manifests/{MANIFEST}.json"),
            serde_json::to_vec(&manifest).unwrap(),
        ),
    ]
}

/// The lake of the test under `root`, holding `data`, published as [`MANIFEST`] from the Mergus
/// example `example` in the directory `catalog`, whose pointer names it.
pub fn publish_in(root: &Path, catalog: &Path, fixture: &Fixture, data: &str, example: &[u8]) {
    let moved_at = SystemClock::new().now_utc().rfc3339_microseconds();
    let pointer = json!({"manifest_id": MANIFEST, "moved_at": moved_at});
    let pointer = (
        format!("envs/{ENVIRONMENT}/latest"),
        serde_json::to_vec(&pointer).unwrap(),
    );
    let documents = published(root, fixture, data, example);
    for (name, bytes) in documents.into_iter().chain([pointer]) {
        let file = catalog.join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }
}

/// The lake of the test under `root`, holding `data`, published as [`MANIFEST`] from the Mergus
/// example `example` and adopted: the catalog, the list of adoptions and the publications.
pub fn publish_and_adopt(
    root: &Path,
    durable: &'static Place,
    fixture: &Fixture,
    data: &str,
    example: &[u8],
) -> (Arc<Adoptions>, Arc<Publications>) {
    let catalog = MemoryCatalog::default();
    for (name, bytes) in published(root, fixture, data, example) {
        catalog.put(&name, bytes);
    }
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
