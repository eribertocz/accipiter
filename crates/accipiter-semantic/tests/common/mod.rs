//! A test implementation of the storage interface, the Menura conformance models at the commit
//! of TEC-3 (TST-3.5) and invented identities.

#![allow(dead_code, reason = "each test file uses a part of the helpers")]

use std::collections::BTreeMap;
use std::future::{Future, poll_fn, ready};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Poll;

use accipiter_ports::{
    Administrator, AdoptedPublication, CatalogDocuments, ConditionalWrite, IssuerId, ManifestId,
    ObjectEntry, ObjectKey, ObjectStore, PublicationState, StoreError, StoredObject, Subject,
    UtcTimestamp, Version,
};

/// The Menura commit of TEC-3.
const MENURA_COMMIT: &str = "eee4a1b059b37b569ba2580816ba82cced80f5be";

/// 2026-11-28T12:00:03.100000999Z, in nanoseconds since the Unix epoch.
pub const NOW: i128 = 1_795_867_203_100_000_999;

pub fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}

/// The directory of one conformance model of Menura, or `None` when the upstream data is
/// absent outside CI.
fn conformance_directory(name: &str) -> Option<PathBuf> {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/upstream/menura")
        .join(MENURA_COMMIT)
        .join("conformance/models")
        .join(name);
    if directory.is_dir() {
        return Some(directory);
    }
    assert!(
        std::env::var_os("CI").is_none(),
        "the Menura conformance models are absent: run `just upstream`"
    );
    println!("skip: the Menura conformance models are absent; run `just upstream`");
    None
}

/// The model document of the conformance model `name`.
pub fn model(name: &str) -> Option<Vec<u8>> {
    let directory = conformance_directory(name)?;
    Some(std::fs::read(directory.join("model.yaml")).unwrap())
}

/// A publication adopted with the catalog documents of the conformance model `name`.
pub fn publication(name: &str) -> Option<PublicationState> {
    let directory = conformance_directory(name)?;
    let read = |file: &str| std::fs::read(directory.join(file)).unwrap();
    let catalog = CatalogDocuments::new(read("catalog-schema.json"), read("catalog-state.json"));
    Some(PublicationState::Adopted(AdoptedPublication::new(
        ManifestId::new("4bf92f3577b34da6a3ce929d0e0e4736").unwrap(),
        UtcTimestamp::from_unix_nanoseconds(NOW),
        catalog,
    )))
}

/// An invented administrator.
pub fn administrator(issuer: &str, subject: &str) -> Administrator {
    Administrator::new(
        IssuerId::new(issuer.to_owned()).unwrap(),
        Subject::new(subject.to_owned()).unwrap(),
    )
}

/// An in-memory place that honors "only if absent" and "only if unchanged", and that a test can
/// take down or make hold writes at a gate.
#[derive(Default)]
pub struct MemoryStore {
    objects: Mutex<BTreeMap<ObjectKey, (Vec<u8>, u64)>>,
    next_version: AtomicUsize,
    pub down: AtomicBool,
    gate: AtomicUsize,
    gate_key: Mutex<Option<ObjectKey>>,
    arrived: AtomicUsize,
    pub writes: AtomicUsize,
}

impl MemoryStore {
    pub fn keys(&self) -> Vec<String> {
        self.objects
            .lock()
            .unwrap()
            .keys()
            .map(|key| key.as_str().to_owned())
            .collect()
    }

    pub fn bytes(&self, key: &str) -> Option<Vec<u8>> {
        let key = ObjectKey::new(key).unwrap();
        self.objects
            .lock()
            .unwrap()
            .get(&key)
            .map(|(bytes, _)| bytes.clone())
    }

    /// Makes the writes to `key` wait until `count` of them have arrived; `None` opens the gate.
    pub fn set_gate(&self, key: Option<&str>, count: usize) {
        *self.gate_key.lock().unwrap() = key.map(|key| ObjectKey::new(key).unwrap());
        self.arrived.store(0, Ordering::SeqCst);
        self.gate.store(count, Ordering::SeqCst);
    }

    fn available(&self) -> Result<(), StoreError> {
        if self.down.load(Ordering::SeqCst) {
            Err(StoreError::Unavailable)
        } else {
            Ok(())
        }
    }

    async fn pass_gate(&self, key: &ObjectKey) {
        if self.gate_key.lock().unwrap().as_ref() != Some(key) {
            return;
        }
        self.arrived.fetch_add(1, Ordering::SeqCst);
        poll_fn(|context| {
            if self.arrived.load(Ordering::SeqCst) >= self.gate.load(Ordering::SeqCst) {
                Poll::Ready(())
            } else {
                context.waker().wake_by_ref();
                Poll::Pending
            }
        })
        .await;
    }

    fn write(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: Option<&Version>,
    ) -> ConditionalWrite {
        let mut objects = self.objects.lock().unwrap();
        let current = objects.get(key).map(|(_, version)| version.to_string());
        let holds = match expected {
            None => current.is_none(),
            Some(expected) => current.as_deref() == expected.entity_tag(),
        };
        if !holds {
            return ConditionalWrite::Rejected;
        }
        self.writes.fetch_add(1, Ordering::SeqCst);
        let version = self.next_version.fetch_add(1, Ordering::SeqCst) as u64;
        objects.insert(key.clone(), (bytes, version));
        ConditionalWrite::Written(Version::new(Some(version.to_string()), None))
    }
}

/// The store, shared between the registries of several replicas and the test.
#[derive(Clone, Default)]
pub struct Shared(pub Arc<MemoryStore>);

impl ObjectStore for Shared {
    async fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> Result<ConditionalWrite, StoreError> {
        self.0.pass_gate(key).await;
        self.0.available()?;
        Ok(self.0.write(key, bytes, None))
    }

    async fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> Result<ConditionalWrite, StoreError> {
        self.0.pass_gate(key).await;
        self.0.available()?;
        Ok(self.0.write(key, bytes, Some(expected)))
    }

    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<StoredObject>, StoreError>> + Send {
        ready(self.0.available().map(|()| {
            self.0
                .objects
                .lock()
                .unwrap()
                .get(key)
                .map(|(bytes, version)| StoredObject {
                    bytes: bytes.clone(),
                    version: Version::new(Some(version.to_string()), None),
                })
        }))
    }

    fn list(
        &self,
        prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StoreError>> + Send {
        ready(self.0.available().map(|()| {
            self.0
                .objects
                .lock()
                .unwrap()
                .iter()
                .filter(|(key, _)| prefix.is_none_or(|prefix| key.is_under(prefix)))
                .map(|(key, (bytes, _))| ObjectEntry {
                    key: key.clone(),
                    size: bytes.len() as u64,
                })
                .collect()
        }))
    }
}
