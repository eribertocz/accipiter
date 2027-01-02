//! A work place in memory for the tests of what is kept in it.

use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::sync::Mutex;

use accipiter_ports::{
    ConditionalWrite, DatedEntry, DatedWorkStore, ObjectEntry, ObjectKey, ObjectStore, StoreError,
    StoredObject, UtcTimestamp, Version, WorkStore,
};

/// One object, with the number of its writes and the instant of the last one.
#[derive(Clone)]
pub(crate) struct Kept {
    pub(crate) bytes: Vec<u8>,
    writes: u64,
    written_at: UtcTimestamp,
}

/// A place in memory, whose versions count the writes of each object, and the instant it writes at.
pub(crate) struct Memory(
    pub(crate) Mutex<BTreeMap<ObjectKey, Kept>>,
    Mutex<UtcTimestamp>,
);

impl Default for Memory {
    fn default() -> Self {
        let epoch = UtcTimestamp::from_unix_nanoseconds(0);
        Self(Mutex::default(), Mutex::new(epoch))
    }
}

impl Memory {
    /// What is written from now on is written at `now`.
    pub(crate) fn at(&self, now: UtcTimestamp) {
        *self.1.lock().unwrap() = now;
    }

    fn put(&self, key: &ObjectKey, bytes: Vec<u8>, writes: u64) -> ConditionalWrite {
        let written_at = *self.1.lock().unwrap();
        let kept = Kept {
            bytes,
            writes,
            written_at,
        };
        self.0.lock().unwrap().insert(key.clone(), kept);
        ConditionalWrite::Written(version(writes))
    }

    fn kept(&self, key: &ObjectKey) -> Option<Kept> {
        self.0.lock().unwrap().get(key).cloned()
    }
}

fn version(number: u64) -> Version {
    Version::new(Some(number.to_string()), None)
}

impl ObjectStore for Memory {
    fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        ready(Ok(match self.kept(key) {
            Some(_) => ConditionalWrite::Rejected,
            None => self.put(key, bytes, 1),
        }))
    }

    fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        ready(Ok(match self.kept(key) {
            Some(kept) if version(kept.writes) == *expected => {
                self.put(key, bytes, kept.writes + 1)
            }
            _ => ConditionalWrite::Rejected,
        }))
    }

    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<StoredObject>, StoreError>> + Send {
        ready(Ok(self.kept(key).map(|kept| StoredObject {
            bytes: kept.bytes,
            version: version(kept.writes),
        })))
    }

    fn list(
        &self,
        prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StoreError>> + Send {
        let objects = self.0.lock().unwrap();
        let under = |key: &ObjectKey| prefix.is_none_or(|prefix| key.is_under(prefix));
        let entries = objects.iter().filter(|(key, _)| under(key));
        let entry = |(key, kept): (&ObjectKey, &Kept)| ObjectEntry {
            key: key.clone(),
            size: u64::try_from(kept.bytes.len()).unwrap(),
        };
        ready(Ok(entries.map(entry).collect()))
    }
}

impl WorkStore for Memory {
    fn delete(&self, key: &ObjectKey) -> impl Future<Output = Result<(), StoreError>> + Send {
        self.0.lock().unwrap().remove(key);
        ready(Ok(()))
    }
}

impl DatedWorkStore for Memory {
    fn list_dated(
        &self,
        prefix: &ObjectKey,
    ) -> impl Future<Output = Result<Vec<DatedEntry>, StoreError>> + Send {
        let objects = self.0.lock().unwrap();
        let entries = objects.iter().filter(|(key, _)| key.is_under(prefix));
        let entry = |(key, kept): (&ObjectKey, &Kept)| DatedEntry {
            key: key.clone(),
            size: u64::try_from(kept.bytes.len()).unwrap(),
            written_at: kept.written_at,
        };
        ready(Ok(entries.map(entry).collect()))
    }
}

pub(crate) fn block_on<F: Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(future)
}
