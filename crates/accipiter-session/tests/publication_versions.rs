//! What the cache reads of the Mergus catalog: the withdrawn publications (SES-6.8, MG-REQ-0256)
//! and the versions a publication introduced (CCH-6.1), with the example manifests Mergus
//! publishes at the commit Accipiter pins (TST-3.5).

#![cfg(test)]

mod common;

use std::sync::Arc;
use std::sync::atomic::Ordering;

use accipiter_ports::{CatalogUnread, DataVersion, ManifestId, PublicationVersions};
use accipiter_session::{MergusEnvironment, MergusVersions};
use common::world::{SharedCatalog, examples};

const FIRST: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
const SECOND: &str = "00f067aa0ba902b7a3ce929d0e0e4736";

struct World {
    catalog: SharedCatalog,
    versions: MergusVersions<SharedCatalog>,
    runtime: tokio::runtime::Runtime,
}

impl World {
    /// The catalog with the first two example publications; `None` without the examples.
    fn new() -> Option<Self> {
        let files = examples()?;
        let catalog = SharedCatalog(Arc::default());
        let environment = MergusEnvironment::new("prod").unwrap();
        let world = Self {
            versions: MergusVersions::new(catalog.clone(), environment),
            catalog,
            runtime: tokio::runtime::Builder::new_current_thread()
                .build()
                .unwrap(),
        };
        world.put(&manifest_key(FIRST), &files["first_manifest.json"]);
        world.put(&manifest_key(SECOND), &files["with_predecessor.json"]);
        Some(world)
    }

    fn put(&self, key: &str, bytes: &[u8]) {
        let mut objects = self.catalog.0.objects.lock().unwrap();
        objects.insert(key.to_owned(), bytes.to_vec());
    }

    fn remove(&self, key: &str) {
        self.catalog.0.objects.lock().unwrap().remove(key);
    }

    fn withdrawn(&self) -> Result<Vec<String>, CatalogUnread> {
        let read = self.runtime.block_on(self.versions.withdrawn())?;
        Ok(read.iter().map(|id| id.as_str().to_owned()).collect())
    }

    fn introduced(&self, id: &str) -> Result<Option<Vec<DataVersion>>, CatalogUnread> {
        let id = ManifestId::new(id).unwrap();
        self.runtime.block_on(self.versions.introduced(&id))
    }
}

fn manifest_key(id: &str) -> String {
    format!("manifests/{id}.json")
}

fn tables(versions: &[DataVersion]) -> Vec<&str> {
    let tables = versions.iter().map(|version| version.table.as_str());
    tables.collect()
}

#[test]
fn ses_6_8_the_withdrawn_publications_are_the_markers_of_the_environment() {
    let Some(world) = World::new() else { return };
    assert_eq!(world.withdrawn(), Ok(vec![]));
    world.put(&format!("envs/prod/withdrawn/{FIRST}.json"), b"{}");
    world.put(&format!("envs/staging/withdrawn/{SECOND}.json"), b"{}");
    world.put("envs/prod/withdrawn/notes.txt", b"");
    assert_eq!(world.withdrawn(), Ok(vec![FIRST.to_owned()]));
    world.catalog.0.unreachable.store(true, Ordering::SeqCst);
    assert_eq!(world.withdrawn(), Err(CatalogUnread));
}

#[test]
fn cch_6_1_a_publication_introduced_what_the_one_before_it_does_not_have() {
    let Some(world) = World::new() else { return };
    let first = world.introduced(FIRST).unwrap().unwrap();
    assert_eq!(tables(&first), ["orders"], "all of them without a previous");
    let second = world.introduced(SECOND).unwrap().unwrap();
    let names = tables(&second);
    assert_ne!(names, [""; 0]);
    assert!(!names.contains(&"orders"), "the first had that version");
    assert!(!names.contains(&"stock"), "a live table has no version");
}

#[test]
fn cch_6_3a_a_manifest_that_cannot_be_read_is_not_a_publication_without_versions() {
    let Some(world) = World::new() else { return };
    let absent = "a".repeat(32);
    assert_eq!(world.introduced(&absent), Ok(None));
    world.put(&manifest_key(FIRST), b"{}");
    assert_eq!(world.introduced(SECOND), Err(CatalogUnread));
    assert_eq!(world.introduced(FIRST), Err(CatalogUnread));
}

#[test]
fn cch_6_3a_without_the_manifest_before_it_a_publication_introduced_all_it_has() {
    let Some(world) = World::new() else { return };
    let introduced = world.introduced(SECOND).unwrap().unwrap();
    world.remove(&manifest_key(FIRST));
    let all = world.introduced(SECOND).unwrap().unwrap();
    assert!(all.len() > introduced.len());
    assert!(introduced.iter().all(|version| all.contains(version)));
}
