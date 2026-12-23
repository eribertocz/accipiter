//! A work place in memory that several replicas share, and that a test can make fail.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use accipiter_ports::{
    ConditionalWrite, ObjectEntry, ObjectKey, ObjectStore, StoreError, StoredObject, Version,
    WorkStore,
};

#[derive(Default)]
pub(super) struct Memory {
    pub(super) objects: Mutex<BTreeMap<ObjectKey, Vec<u8>>>,
    /// Whether every call fails.
    pub(super) down: AtomicBool,
    /// How many calls it received.
    pub(super) calls: AtomicUsize,
}

impl Memory {
    pub(super) fn keys(&self) -> Vec<String> {
        let objects = self.objects.lock().unwrap();
        objects.keys().map(|key| key.as_str().to_owned()).collect()
    }

    pub(super) fn put(&self, key: &str, text: &str) {
        let key = ObjectKey::new(key).unwrap();
        self.objects.lock().unwrap().insert(key, text.into());
    }

    async fn called(&self) -> Result<(), StoreError> {
        tokio::task::yield_now().await;
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.down.load(Ordering::SeqCst) {
            return Err(StoreError::Unavailable);
        }
        Ok(())
    }
}

/// The work place as one replica holds it.
#[derive(Clone, Default)]
pub(super) struct Shared(pub(super) Arc<Memory>);

impl ObjectStore for Shared {
    async fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> Result<ConditionalWrite, StoreError> {
        self.0.called().await?;
        let mut objects = self.0.objects.lock().unwrap();
        if objects.contains_key(key) {
            return Ok(ConditionalWrite::Rejected);
        }
        objects.insert(key.clone(), bytes);
        Ok(ConditionalWrite::Written(Version::new(None, None)))
    }

    fn update(
        &self,
        _key: &ObjectKey,
        _bytes: Vec<u8>,
        _expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        std::future::ready(Err(StoreError::Unavailable))
    }

    async fn read(&self, key: &ObjectKey) -> Result<Option<StoredObject>, StoreError> {
        self.0.called().await?;
        let objects = self.0.objects.lock().unwrap();
        Ok(objects.get(key).map(|bytes| StoredObject {
            bytes: bytes.clone(),
            version: Version::new(None, None),
        }))
    }

    async fn list(&self, prefix: Option<&ObjectKey>) -> Result<Vec<ObjectEntry>, StoreError> {
        self.0.called().await?;
        let objects = self.0.objects.lock().unwrap();
        let under = |key: &&ObjectKey| prefix.is_none_or(|prefix| key.is_under(prefix));
        let entry = |key: &ObjectKey| ObjectEntry {
            key: key.clone(),
            size: 0,
        };
        Ok(objects.keys().filter(under).map(entry).collect())
    }
}

impl WorkStore for Shared {
    async fn delete(&self, key: &ObjectKey) -> Result<(), StoreError> {
        self.0.called().await?;
        self.0.objects.lock().unwrap().remove(key);
        Ok(())
    }
}
