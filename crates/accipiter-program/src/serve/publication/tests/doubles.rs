//! The upstream test data of the adoption tests (TST-3.5), and their test implementations: the
//! Mergus catalog, the durable place, the active model, the audit log and the technical events,
//! all in memory.

use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::num::NonZeroU64;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use accipiter_ports::{
    ActiveModel, ActiveModelState, ActiveModels, AuditError, AuditEvent, AuditTrail, Clock,
    ConditionalWrite, ManifestId, Markers, ModelRegistryError, ModelVersion, ObjectEntry,
    ObjectKey, ObjectStore, PortFuture, ReadOnlyStore, RecordPosition, StoreError, StoredObject,
    TestClock, UtcTimestamp, Version, Withdrawal, WithdrawalWatch,
};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

use super::{POINTER_KEY, SCHEMA_KEY, START, STATE_KEY};

const MERGUS_COMMIT: &str = "9989f3944adb52786f3e6400269cd0a18324c770";
const MENURA_COMMIT: &str = "1f5b3a1a2206236c17aa5cbde71cf989d674043c";

/// The file `path` of the upstream `project`, or `None` when it is absent outside CI.
fn upstream(project: &str, commit: &str, path: &str) -> Option<Vec<u8>> {
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/upstream")
        .join(project)
        .join(commit)
        .join(path);
    let Ok(bytes) = std::fs::read(&file) else {
        assert!(
            std::env::var_os("CI").is_none(),
            "{} is absent: run `just upstream`",
            file.display()
        );
        println!("skip: the upstream test data is absent; run `just upstream`");
        return None;
    };
    Some(bytes)
}

pub(super) fn mergus_example(name: &str) -> Option<Vec<u8>> {
    upstream(
        "mergus",
        MERGUS_COMMIT,
        &format!("schemas/mergus_manifest/v1/{name}"),
    )
}

/// The model, catalog schema and catalog state of one conformance model of Menura.
pub(super) fn menura_model(name: &str) -> Option<[Vec<u8>; 3]> {
    let file = |file: &str| {
        upstream(
            "menura",
            MENURA_COMMIT,
            &format!("conformance/models/{name}/{file}"),
        )
    };
    Some([
        file("model.yaml")?,
        file("catalog-schema.json")?,
        file("catalog-state.json")?,
    ])
}

pub(super) fn manifest_id(manifest: &[u8]) -> String {
    let value: serde_json::Value = serde_json::from_slice(manifest).unwrap();
    value["manifest_id"].as_str().unwrap().to_owned()
}

/// The folder of the markers of `prod`.
pub(super) const MARKERS: &str = "envs/prod/withdrawn";

/// A Mergus catalog in memory, which counts the reads of the pointer.
#[derive(Default)]
pub(super) struct MemoryCatalog {
    objects: Mutex<BTreeMap<String, Vec<u8>>>,
    pub(super) pointer_reads: AtomicUsize,
}

impl MemoryCatalog {
    /// A catalog where `manifest` is published in `prod` with the documents `schema` and `state`.
    pub(super) fn published(manifest: &[u8], schema: &[u8], state: &[u8]) -> Self {
        let catalog = Self::default();
        catalog.publish(manifest, schema, state);
        catalog
    }

    /// Publishes `manifest` with the documents `schema` and `state`, and moves the pointer.
    pub(super) fn publish(&self, manifest: &[u8], schema: &[u8], state: &[u8]) {
        let id = manifest_id(manifest);
        self.put(&format!("manifests/{id}.json"), manifest);
        self.put(SCHEMA_KEY, schema);
        self.put(STATE_KEY, state);
        let pointer = format!(r#"{{"manifest_id":"{id}","moved_at":"2026-11-29T12:00:01.000Z"}}"#);
        self.put(POINTER_KEY, pointer.as_bytes());
    }

    fn put(&self, key: &str, bytes: &[u8]) {
        self.objects
            .lock()
            .unwrap()
            .insert(key.to_owned(), bytes.to_vec());
    }

    /// Marks `manifest_id` as withdrawn, as Mergus does before it moves the pointer.
    pub(super) fn withdraw(&self, manifest_id: &str) {
        self.put(&format!("{MARKERS}/{manifest_id}.json"), b"{}");
    }

    /// The publications with a marker.
    fn marked(&self) -> Vec<ManifestId> {
        let objects = self.objects.lock().unwrap();
        let names = objects
            .keys()
            .filter_map(|key| key.strip_prefix(MARKERS)?.strip_prefix('/'));
        let ids = names.map(|name| ManifestId::new(name.trim_end_matches(".json")).unwrap());
        ids.collect()
    }

    pub(super) fn remove(&self, key: &str) {
        self.objects.lock().unwrap().remove(key);
    }
}

impl ReadOnlyStore for Shared<MemoryCatalog> {
    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, StoreError>> + Send {
        if key.as_str() == POINTER_KEY {
            self.pointer_reads.fetch_add(1, Ordering::SeqCst);
        }
        ready(Ok(self.objects.lock().unwrap().get(key.as_str()).cloned()))
    }

    fn list(
        &self,
        prefix: &ObjectKey,
    ) -> impl std::future::Future<Output = Result<Vec<ObjectKey>, StoreError>> + Send {
        let folder = format!("{}/", prefix.as_str());
        let objects = self.objects.lock().unwrap();
        let keys = objects.keys().filter(|key| key.starts_with(&folder));
        std::future::ready(Ok(keys.filter_map(|key| ObjectKey::new(key)).collect()))
    }
}

/// A double shared between the adopter and the test.
pub(super) struct Shared<T>(pub(super) Arc<T>);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> std::ops::Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

/// The durable place in memory, whose reads and writes can be made to fail.
#[derive(Default)]
pub(super) struct Durable {
    objects: Mutex<BTreeMap<ObjectKey, Vec<u8>>>,
    pub(super) fails: AtomicBool,
}

impl Durable {
    fn failing(&self) -> Result<(), StoreError> {
        if self.fails.load(Ordering::SeqCst) {
            Err(StoreError::Unavailable)
        } else {
            Ok(())
        }
    }

    pub(super) fn keys(&self) -> Vec<String> {
        let objects = self.objects.lock().unwrap();
        objects.keys().map(|key| key.as_str().to_owned()).collect()
    }
}

impl ObjectStore for Shared<Durable> {
    fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        ready(self.failing().map(|()| {
            let mut objects = self.objects.lock().unwrap();
            if objects.contains_key(key) {
                return ConditionalWrite::Rejected;
            }
            objects.insert(key.clone(), bytes);
            ConditionalWrite::Written(Version::new(None, None))
        }))
    }

    fn update(
        &self,
        _key: &ObjectKey,
        _bytes: Vec<u8>,
        _expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        ready(Err(StoreError::Unavailable))
    }

    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<StoredObject>, StoreError>> + Send {
        ready(self.failing().map(|()| {
            let objects = self.objects.lock().unwrap();
            objects.get(key).map(|bytes| StoredObject {
                bytes: bytes.clone(),
                version: Version::new(None, None),
            })
        }))
    }

    fn list(
        &self,
        _prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StoreError>> + Send {
        ready(Err(StoreError::Unavailable))
    }
}

/// What Mergus does at a moment of a read.
type Move = Box<dyn FnOnce(&MemoryCatalog) + Send>;

/// A cache that lists the markers of `catalog`, and gives the withdrawals of the test once.
#[derive(Default)]
pub(super) struct ToldCache {
    pub(super) catalog: Mutex<Option<Shared<MemoryCatalog>>>,
    /// Whether the markers cannot be listed.
    pub(super) fails: AtomicBool,
    /// What Mergus does right before the markers are listed, and right after.
    pub(super) before: Mutex<Option<Move>>,
    pub(super) after: Mutex<Option<Move>>,
    pub(super) withdrawn: Mutex<Vec<Withdrawal>>,
}

impl WithdrawalWatch for ToldCache {
    fn read_markers(&self) -> PortFuture<'_, Option<Markers>> {
        let catalog = self.catalog.lock().unwrap().clone();
        let mut marked = Vec::new();
        if let Some(catalog) = catalog {
            if let Some(first) = self.before.lock().unwrap().take() {
                first(&catalog);
            }
            marked = catalog.marked();
            if let Some(then) = self.after.lock().unwrap().take() {
                then(&catalog);
            }
        }
        let began = TestClock::new(UtcTimestamp::from_unix_nanoseconds(START)).now_monotonic();
        let fails = self.fails.load(Ordering::SeqCst);
        Box::pin(ready((!fails).then_some(Markers { began, marked })))
    }

    fn withdraw<'a>(&'a self, _markers: &'a Markers) -> PortFuture<'a, Vec<Withdrawal>> {
        Box::pin(ready(std::mem::take(&mut *self.withdrawn.lock().unwrap())))
    }
}

/// The active model of the tests, or a registry that cannot be read.
pub(super) struct Models(pub(super) Mutex<Result<ActiveModelState, ModelRegistryError>>);

impl Models {
    pub(super) fn active(content: Option<&[u8]>) -> Self {
        let state = content.map_or(ActiveModelState::None, |content| {
            ActiveModelState::Active(ActiveModel::new(
                ModelVersion::new(&"a".repeat(64)).unwrap(),
                UtcTimestamp::from_unix_nanoseconds(START),
                content.to_vec(),
            ))
        });
        Self(Mutex::new(Ok(state)))
    }
}

impl ActiveModels for Models {
    fn active_model(&self) -> PortFuture<'_, Result<ActiveModelState, ModelRegistryError>> {
        Box::pin(ready(self.0.lock().unwrap().clone()))
    }
}

/// An audit log that keeps the events it is given, or refuses them.
#[derive(Default)]
pub(super) struct Audit {
    pub(super) events: Mutex<Vec<AuditEvent>>,
    pub(super) refuses: AtomicBool,
}

impl AuditTrail for Audit {
    fn record<'a>(
        &'a self,
        event: &'a AuditEvent,
    ) -> PortFuture<'a, Result<RecordPosition, AuditError>> {
        if self.refuses.load(Ordering::SeqCst) {
            return Box::pin(ready(Err(AuditError::Unavailable)));
        }
        self.events.lock().unwrap().push(event.clone());
        Box::pin(ready(Ok(RecordPosition {
            chain_id: "chain".to_owned(),
            seq: NonZeroU64::MIN,
            hash: format!("sha256:{}", "0".repeat(64)),
            recorded_at: UtcTimestamp::from_unix_nanoseconds(0),
        })))
    }
}

/// The fields of every event emitted, as text.
#[derive(Clone, Default)]
pub(super) struct Events(pub(super) Arc<Mutex<Vec<BTreeMap<String, String>>>>);

struct Fields<'a>(&'a mut BTreeMap<String, String>);

impl Visit for Fields<'_> {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().to_owned(), value.to_owned());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0.insert(field.name().to_owned(), format!("{value:?}"));
    }
}

impl Subscriber for Events {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut fields = BTreeMap::new();
        fields.insert("target".to_owned(), event.metadata().target().to_owned());
        event.record(&mut Fields(&mut fields));
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(fields);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}
