//! A work place in memory that several replicas share, with the versions of its objects, and that
//! a test can make fail.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use accipiter_ports::{
    ConditionalWrite, ObjectEntry, ObjectKey, ObjectStore, StoreError, StoredObject, Version,
    WorkStore,
};

#[derive(Default)]
pub struct Memory {
    objects: Mutex<BTreeMap<String, (u64, Vec<u8>)>>,
    writes: AtomicU64,
    /// Whether every call fails.
    pub down: AtomicBool,
    /// Whether a write is done and its answer lost.
    pub loses_answers: AtomicBool,
    /// Whether another write always comes first, so that every write is rejected.
    pub loses_races: AtomicBool,
    /// The key that is listed and cannot be read.
    pub unreadable: Mutex<Option<String>>,
}

impl Memory {
    pub fn keys(&self) -> Vec<String> {
        self.objects.lock().unwrap().keys().cloned().collect()
    }

    pub fn text(&self, key: &str) -> Option<String> {
        let objects = self.objects.lock().unwrap();
        let (_, bytes) = objects.get(key)?;
        Some(String::from_utf8(bytes.clone()).unwrap())
    }

    /// Removes what is at `key`.
    pub fn remove(&self, key: &str) {
        self.objects.lock().unwrap().remove(key);
    }

    pub fn writes(&self) -> u64 {
        self.writes.load(Ordering::SeqCst)
    }

    /// Writes `bytes` at `key`, whatever is there.
    pub fn put(&self, key: &str, bytes: Vec<u8>) -> Version {
        let version = self.writes.fetch_add(1, Ordering::SeqCst) + 1;
        let mut objects = self.objects.lock().unwrap();
        objects.insert(key.to_owned(), (version, bytes));
        named(version)
    }

    fn version(&self, key: &ObjectKey) -> Option<Version> {
        let objects = self.objects.lock().unwrap();
        objects
            .get(key.as_str())
            .map(|(version, _)| named(*version))
    }

    fn write(&self, key: &ObjectKey, bytes: Vec<u8>) -> Result<ConditionalWrite, StoreError> {
        if self.loses_races.load(Ordering::SeqCst) {
            return Ok(ConditionalWrite::Rejected);
        }
        let version = self.put(key.as_str(), bytes);
        if self.loses_answers.load(Ordering::SeqCst) {
            return Err(StoreError::Unavailable);
        }
        Ok(ConditionalWrite::Written(version))
    }

    async fn called(&self) -> Result<(), StoreError> {
        tokio::task::yield_now().await;
        if self.down.load(Ordering::SeqCst) {
            return Err(StoreError::Unavailable);
        }
        Ok(())
    }
}

fn named(version: u64) -> Version {
    Version::new(Some(version.to_string()), None)
}

/// The work place as one replica holds it.
#[derive(Clone, Default)]
pub struct Shared(pub Arc<Memory>);

impl ObjectStore for Shared {
    async fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> Result<ConditionalWrite, StoreError> {
        self.0.called().await?;
        if self.0.version(key).is_some() {
            return Ok(ConditionalWrite::Rejected);
        }
        self.0.write(key, bytes)
    }

    async fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> Result<ConditionalWrite, StoreError> {
        self.0.called().await?;
        if self.0.version(key).as_ref() != Some(expected) {
            return Ok(ConditionalWrite::Rejected);
        }
        self.0.write(key, bytes)
    }

    async fn read(&self, key: &ObjectKey) -> Result<Option<StoredObject>, StoreError> {
        self.0.called().await?;
        if self.0.unreadable.lock().unwrap().as_deref() == Some(key.as_str()) {
            return Err(StoreError::Unavailable);
        }
        let objects = self.0.objects.lock().unwrap();
        let found = objects.get(key.as_str());
        Ok(found.map(|(version, bytes)| StoredObject {
            bytes: bytes.clone(),
            version: named(*version),
        }))
    }

    async fn list(&self, prefix: Option<&ObjectKey>) -> Result<Vec<ObjectEntry>, StoreError> {
        self.0.called().await?;
        let keys = self.0.keys().into_iter();
        let keys = keys.filter_map(|key| ObjectKey::new(&key));
        let under = keys.filter(|key| prefix.is_none_or(|prefix| key.is_under(prefix)));
        Ok(under.map(|key| ObjectEntry { key, size: 0 }).collect())
    }
}

impl WorkStore for Shared {
    async fn delete(&self, key: &ObjectKey) -> Result<(), StoreError> {
        self.0.called().await?;
        self.0.objects.lock().unwrap().remove(key.as_str());
        Ok(())
    }
}
