//! What Mergus publishes in the test of a pinned session, in a catalog in memory: the catalog
//! documents of the model and the manifests.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use accipiter_ports::{ObjectKey, ReadOnlyStore, StoreError};

use crate::lake::{Lake, Snapshots, catalog_state, manifest};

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

/// Publishes, as Mergus would, the manifest `id` over `lake` at `snapshots`, with the catalog
/// documents it names.
pub fn publish(
    catalog: &MemoryCatalog,
    inputs: &Inputs,
    id: &str,
    lake: &Lake,
    snapshots: Snapshots,
) {
    let manifest = manifest(&inputs.example, id, lake, snapshots);
    let schema = fs::read(inputs.model.join("catalog-schema.json")).unwrap();
    catalog.put("ducklake%3Aprod/schema/42.json", schema);
    catalog.put(
        &format!("ducklake%3Aprod/state/state-{}.json", snapshots.own),
        catalog_state(&inputs.model, snapshots),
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
