//! The cases of the tier the replicas share over a real work place (TST-3.6): a bucket of the
//! S3-compatible server, or a local directory. Each case is written once and both run it.
//!
//! The place really stores, lists and removes; how long it takes, and whether it answers, is what
//! a test says, because a real store is not slow when a test asks.

#![allow(dead_code, reason = "each test file uses a part of the helpers")]

pub mod cases;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accipiter_cache::{CacheKey, CacheSizes, ReplicaCache, SharedParts, SharedSettings};
use accipiter_ports::{
    ByteSize, CacheMonitor, CachePartition, DataVersion, DatedEntry, ObjectContent, ObjectKey,
    OpenedObject, PortFuture, ResultCache, ResultFacts, ResultKey, SharedStore, StoreError,
    StoreRoom, SystemRandomness, TestClock, UtcTimestamp,
};
use accipiter_storage::places::{ObjectPlace as _, Places, WorkPlace};
use arrow::array::{Int64Array, RecordBatch};
use arrow::datatypes::{DataType, Field, Schema};

/// What a store adds to the time it really takes.
#[derive(Clone, Copy, Default)]
pub struct Slowness {
    pub down: bool,
    pub begins_after: Duration,
    pub ends_after: Duration,
}

/// A real work place, with what a test adds to it.
pub struct Slowed {
    work: &'static WorkPlace,
    slowness: Mutex<Slowness>,
    pub opened: AtomicUsize,
    /// The openings that ended with an answer of the place, waited for or not.
    pub answered: AtomicUsize,
    pub removed: AtomicUsize,
}

impl Slowed {
    pub fn set(&self, slowness: Slowness) {
        *self.slowness.lock().unwrap() = slowness;
    }

    /// Whether this replica believes that the place holds 80 % of its cap.
    pub fn is_near_full(&self) -> bool {
        self.work.fill().is_near_full()
    }

    async fn begin(&self) -> Result<Duration, StoreError> {
        let slowness = *self.slowness.lock().unwrap();
        tokio::time::sleep(slowness.begins_after).await;
        if slowness.down {
            return Err(StoreError::Unavailable);
        }
        Ok(slowness.ends_after)
    }
}

struct SlowedContent {
    content: Box<dyn ObjectContent>,
    wait: Duration,
}

impl ObjectContent for SlowedContent {
    fn next_part(&mut self) -> PortFuture<'_, Result<Option<Vec<u8>>, StoreError>> {
        Box::pin(async {
            tokio::time::sleep(std::mem::take(&mut self.wait)).await;
            self.content.next_part().await
        })
    }
}

impl SharedStore for Slowed {
    fn open<'a>(
        &'a self,
        key: &'a ObjectKey,
    ) -> PortFuture<'a, Result<Option<OpenedObject>, StoreError>> {
        Box::pin(async {
            self.opened.fetch_add(1, Ordering::SeqCst);
            let wait = self.begin().await?;
            let opened = self.work.open(key).await?;
            self.answered.fetch_add(1, Ordering::SeqCst);
            Ok(opened.map(|OpenedObject { size, content }| OpenedObject {
                size,
                content: Box::new(SlowedContent { content, wait }),
            }))
        })
    }

    fn create<'a>(
        &'a self,
        key: &'a ObjectKey,
        bytes: Vec<u8>,
    ) -> PortFuture<'a, Result<bool, StoreError>> {
        Box::pin(async {
            self.begin().await?;
            SharedStore::create(self.work, key, bytes).await
        })
    }

    fn admit(&self, bytes: u64) -> Option<Box<dyn StoreRoom>> {
        self.work.admit(bytes)
    }

    fn create_in<'a>(
        &'a self,
        room: Box<dyn StoreRoom>,
        key: &'a ObjectKey,
        bytes: Vec<u8>,
    ) -> PortFuture<'a, Result<bool, StoreError>> {
        Box::pin(async {
            self.begin().await?;
            self.work.create_in(room, key, bytes).await
        })
    }

    fn remove<'a>(
        &'a self,
        key: &'a ObjectKey,
        size: u64,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        self.removed.fetch_add(1, Ordering::SeqCst);
        self.work.remove(key, size)
    }

    fn recount<'a>(
        &'a self,
        folders: &'a [ObjectKey],
    ) -> PortFuture<'a, Result<Vec<DatedEntry>, StoreError>> {
        self.work.recount(folders)
    }
}

/// Counts the entries that did not verify.
#[derive(Default)]
pub struct Corrupt(AtomicUsize);

impl Corrupt {
    pub fn told(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

impl CacheMonitor for Corrupt {
    fn entry_corrupt(&self) -> PortFuture<'_, ()> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(std::future::ready(()))
    }
}

/// Three replicas over one work place, each with its own opening of it.
pub struct Installation {
    pub clock: Arc<TestClock>,
    pub stores: Vec<Arc<Slowed>>,
    pub corrupt: Arc<Corrupt>,
}

/// The configuration of a replica that a case changes.
#[derive(Clone, Copy)]
pub struct Replica {
    /// Which of the three it is.
    pub number: usize,
    pub encryption: u8,
    pub max_bytes: u64,
    pub max_entries: u64,
    /// How many milliseconds it waits for the store to begin to answer. Long unless a case is
    /// about it: a loaded machine is not a store that fails.
    pub lookup: u64,
    /// How many milliseconds it waits for a whole entry.
    pub read: u64,
}

impl Replica {
    pub fn number(number: usize) -> Self {
        Self {
            number,
            encryption: 1,
            max_bytes: 1 << 30,
            max_entries: 100_000,
            lookup: 1_000,
            read: 2_000,
        }
    }
}

impl Installation {
    /// The installation whose replicas opened `places`, at the time `now`, with an empty cache.
    pub async fn over(places: &[&'static Places], now: UtcTimestamp) -> Self {
        let stores = places.iter().map(|places| {
            Arc::new(Slowed {
                work: places.work(),
                slowness: Mutex::default(),
                opened: AtomicUsize::new(0),
                answered: AtomicUsize::new(0),
                removed: AtomicUsize::new(0),
            })
        });
        let installation = Self {
            clock: Arc::new(TestClock::new(now)),
            stores: stores.collect(),
            corrupt: Arc::default(),
        };
        let work = installation.work();
        let folders = ["cache", "cache-passes"].map(object);
        for found in work.recount(&folders).await.unwrap() {
            work.remove(&found.key, found.size).await.unwrap();
        }
        installation
    }

    pub fn work(&self) -> &'static WorkPlace {
        self.stores[0].work
    }

    /// A replica with nothing in memory.
    pub fn replica(&self, replica: Replica) -> Arc<ReplicaCache> {
        let sizes = CacheSizes {
            max_entry: ByteSize::new(1 << 20),
            max_memory: ByteSize::new(64 << 20),
        };
        let settings = SharedSettings {
            max_bytes: ByteSize::new(replica.max_bytes),
            max_entries: replica.max_entries,
            lookup_timeout: Duration::from_millis(replica.lookup),
            read_timeout: Duration::from_millis(replica.read),
        };
        let parts = SharedParts {
            store: Arc::clone(&self.stores[replica.number]) as _,
            key: CacheKey::new(&[replica.encryption; 32]).unwrap(),
            clock: Arc::clone(&self.clock) as _,
            randomness: Arc::new(SystemRandomness::new()),
            monitor: Arc::clone(&self.corrupt) as _,
            engine_versions: vec![ENGINE_VERSION.to_owned()],
        };
        Arc::new(ReplicaCache::with_shared(sizes, settings, parts))
    }

    /// The entries of the tier, by name.
    pub async fn entries(&self) -> Vec<DatedEntry> {
        let mut entries = self.work().recount(&[object("cache")]).await.unwrap();
        entries.sort_unstable_by(|left, right| left.key.cmp(&right.key));
        entries
    }

    /// Waits until the tier has `count` entries.
    pub async fn wait_for(&self, count: usize) -> Vec<DatedEntry> {
        for _ in 0..1_000 {
            let entries = self.entries().await;
            if entries.len() == count {
                return entries;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the tier never had {count} entries");
    }

    /// The whole object at `name`.
    pub async fn read(&self, name: &ObjectKey) -> Vec<u8> {
        let mut opened = self.work().open(name).await.unwrap().unwrap();
        let mut content = Vec::new();
        while let Some(part) = opened.content.next_part().await.unwrap() {
            content.extend(part);
        }
        content
    }

    /// Puts `bytes` at `name`, instead of what is there.
    pub async fn put(&self, name: &ObjectKey, bytes: Vec<u8>) {
        self.work().remove(name, 0).await.unwrap();
        assert!(SharedStore::create(self.work(), name, bytes).await.unwrap());
    }
}

/// The version of the engine of every result.
pub const ENGINE_VERSION: &str = "1.0.0";

pub fn object(text: &str) -> ObjectKey {
    ObjectKey::new(text).unwrap()
}

pub fn key(name: &str) -> ResultKey {
    ResultKey {
        partition: CachePartition {
            dialect: "test".to_owned(),
            engine_version: ENGINE_VERSION.to_owned(),
        },
        key: name.to_owned(),
    }
}

/// The rows of the results.
pub fn rows(count: i64) -> RecordBatch {
    let schema = Schema::new(vec![Field::new("number", DataType::Int64, false)]);
    let numbers = Int64Array::from_iter_values(0..count);
    RecordBatch::try_new(Arc::new(schema), vec![Arc::new(numbers)]).unwrap()
}

/// Stores a result of `count` rows under `name`.
pub fn store(cache: &ReplicaCache, name: &str, count: i64) {
    let version = DataVersion {
        table: "secret.table".to_owned(),
        token: "secret-token".to_owned(),
    };
    let mut gathering = cache.gather(&key(name), Some([version].into_iter().collect()));
    gathering.add(&rows(count), 8).unwrap();
    let facts = ResultFacts {
        rows: u64::try_from(count).unwrap(),
        bytes: 8,
        fingerprint: "secret-fingerprint".to_owned(),
        computed_at: UtcTimestamp::from_unix_nanoseconds(1),
        plan_hash: "secret-plan".to_owned(),
    };
    gathering.finish(facts).unwrap();
}

/// The rows `cache` finds under `name`.
pub async fn found(cache: &ReplicaCache, name: &str) -> Option<usize> {
    let found = cache.find(&key(name)).await?;
    Some(found.batches.iter().map(|kept| kept.batch.num_rows()).sum())
}
