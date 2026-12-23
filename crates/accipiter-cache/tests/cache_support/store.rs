//! A work place in memory, which answers when and how a test says.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use accipiter_ports::{
    Clock, DatedEntry, ObjectContent, ObjectKey, OpenedObject, PortFuture, SharedStore, StoreError,
    StoreRoom, TestClock, UtcTimestamp,
};

/// How the store answers.
#[derive(Debug, Clone, Copy, Default)]
pub struct Behavior {
    /// It answers nothing but an error.
    pub down: bool,
    /// It takes this long to begin to answer.
    pub begins_after: Duration,
    /// It takes this long to give the content.
    pub ends_after: Duration,
    /// What it states of the size of an object that is not its size.
    pub misstated: i64,
    /// It has no room for another object.
    pub full: bool,
}

/// The content of each object and when it was written, by name.
type Objects = BTreeMap<String, (Arc<Vec<u8>>, UtcTimestamp)>;

/// The objects, and what was asked.
pub struct MemoryStore {
    clock: Arc<TestClock>,
    objects: Mutex<Objects>,
    behavior: Mutex<Behavior>,
    /// The bytes that entries may still take, those being written included.
    room: Arc<Mutex<u64>>,
    refuses_removals: AtomicBool,
    refuses_listings: AtomicBool,
    refuses_results: AtomicBool,
    pub opened: AtomicUsize,
    pub created: AtomicUsize,
    pub removed: AtomicUsize,
    pub listed: AtomicUsize,
    removing: AtomicUsize,
    /// The most removals there were at once.
    pub removing_at_most: AtomicUsize,
}

impl MemoryStore {
    /// An empty store whose objects are written at the time of `clock`.
    pub fn new(clock: Arc<TestClock>) -> Arc<Self> {
        Arc::new(Self {
            clock,
            objects: Mutex::default(),
            behavior: Mutex::default(),
            room: Arc::new(Mutex::new(u64::MAX)),
            refuses_removals: AtomicBool::new(false),
            refuses_listings: AtomicBool::new(false),
            refuses_results: AtomicBool::new(false),
            opened: AtomicUsize::new(0),
            created: AtomicUsize::new(0),
            removed: AtomicUsize::new(0),
            listed: AtomicUsize::new(0),
            removing: AtomicUsize::new(0),
            removing_at_most: AtomicUsize::new(0),
        })
    }

    pub fn behave(&self, behavior: Behavior) {
        *self.behavior.lock().unwrap() = behavior;
    }

    /// Leaves room for entries of `bytes` bytes from now on.
    pub fn leave_room(&self, bytes: u64) {
        *self.room.lock().unwrap() = bytes;
    }

    /// Fails every removal from now on, if `refuse`.
    pub fn refuse_removals(&self, refuse: bool) {
        self.refuses_removals.store(refuse, Ordering::SeqCst);
    }

    /// Fails every listing from now on, if `refuse`.
    pub fn refuse_listings(&self, refuse: bool) {
        self.refuses_listings.store(refuse, Ordering::SeqCst);
    }

    /// Fails every writing of the result of a pass from now on, if `refuse`.
    pub fn refuse_results(&self, refuse: bool) {
        self.refuses_results.store(refuse, Ordering::SeqCst);
    }

    /// Takes every object away and forgets what was asked.
    pub fn empty(&self) {
        self.objects().clear();
        for count in [&self.opened, &self.created, &self.removed, &self.listed] {
            count.store(0, Ordering::SeqCst);
        }
    }

    /// The names of the objects, in order.
    pub fn names(&self) -> Vec<String> {
        self.objects().keys().cloned().collect()
    }

    pub fn get(&self, name: &str) -> Option<Vec<u8>> {
        let objects = self.objects();
        objects.get(name).map(|(bytes, _)| bytes.to_vec())
    }

    /// Puts `bytes` at `name` as if they had been written at `written_at`.
    pub fn put_at(&self, name: &str, bytes: Vec<u8>, written_at: UtcTimestamp) {
        let object = (Arc::new(bytes), written_at);
        self.objects().insert(name.to_owned(), object);
    }

    pub fn put(&self, name: &str, bytes: Vec<u8>) {
        self.put_at(name, bytes, self.clock.now_utc());
    }

    fn objects(&self) -> MutexGuard<'_, Objects> {
        self.objects.lock().unwrap()
    }

    /// Begins to answer; how long the content takes.
    async fn answer(&self) -> Result<Duration, StoreError> {
        let behavior = *self.behavior.lock().unwrap();
        tokio::time::sleep(behavior.begins_after).await;
        if behavior.down {
            return Err(StoreError::Unavailable);
        }
        Ok(behavior.ends_after)
    }
}

/// A content in parts of 64 KiB, given after a wait.
struct Content {
    bytes: Arc<Vec<u8>>,
    given: usize,
    wait: Duration,
}

impl ObjectContent for Content {
    fn next_part(&mut self) -> PortFuture<'_, Result<Option<Vec<u8>>, StoreError>> {
        Box::pin(async {
            tokio::time::sleep(std::mem::take(&mut self.wait)).await;
            let rest = &self.bytes[self.given..];
            let part = &rest[..rest.len().min(64 << 10)];
            self.given += part.len();
            Ok((!part.is_empty()).then(|| part.to_vec()))
        })
    }
}

/// The room of one entry, given back unless it was kept.
struct Room {
    left: Arc<Mutex<u64>>,
    bytes: u64,
}

impl StoreRoom for Room {
    fn keep(mut self: Box<Self>) {
        self.bytes = 0;
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        *self.left.lock().unwrap() += self.bytes;
    }
}

impl SharedStore for MemoryStore {
    fn open<'a>(
        &'a self,
        key: &'a ObjectKey,
    ) -> PortFuture<'a, Result<Option<OpenedObject>, StoreError>> {
        Box::pin(async {
            self.opened.fetch_add(1, Ordering::SeqCst);
            let wait = self.answer().await?;
            let misstated = self.behavior.lock().unwrap().misstated;
            let bytes = self.get(key.as_str());
            Ok(bytes.map(|bytes| OpenedObject {
                size: u64::try_from(bytes.len())
                    .unwrap()
                    .saturating_add_signed(misstated),
                content: Box::new(Content {
                    bytes: Arc::new(bytes),
                    given: 0,
                    wait,
                }),
            }))
        })
    }

    fn create<'a>(
        &'a self,
        key: &'a ObjectKey,
        bytes: Vec<u8>,
    ) -> PortFuture<'a, Result<bool, StoreError>> {
        Box::pin(async {
            self.created.fetch_add(1, Ordering::SeqCst);
            self.answer().await?;
            if key.as_str().ends_with("/result") && self.refuses_results.load(Ordering::SeqCst) {
                return Err(StoreError::Unavailable);
            }
            if self.behavior.lock().unwrap().full {
                return Err(StoreError::Full);
            }
            if self.get(key.as_str()).is_some() {
                return Ok(false);
            }
            self.put(key.as_str(), bytes);
            Ok(true)
        })
    }

    fn admit(&self, bytes: u64) -> Option<Box<dyn StoreRoom>> {
        let mut room = self.room.lock().unwrap();
        *room = room.checked_sub(bytes)?;
        let left = Arc::clone(&self.room);
        Some(Box::new(Room { left, bytes }))
    }

    fn create_in<'a>(
        &'a self,
        room: Box<dyn StoreRoom>,
        key: &'a ObjectKey,
        bytes: Vec<u8>,
    ) -> PortFuture<'a, Result<bool, StoreError>> {
        Box::pin(async move {
            let written = self.create(key, bytes).await?;
            if written {
                room.keep();
            }
            Ok(written)
        })
    }

    fn remove<'a>(
        &'a self,
        key: &'a ObjectKey,
        size: u64,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        Box::pin(async move {
            self.removed.fetch_add(1, Ordering::SeqCst);
            let removing = self.removing.fetch_add(1, Ordering::SeqCst) + 1;
            self.removing_at_most.fetch_max(removing, Ordering::SeqCst);
            tokio::task::yield_now().await;
            self.removing.fetch_sub(1, Ordering::SeqCst);
            self.answer().await?;
            if self.refuses_removals.load(Ordering::SeqCst) {
                return Err(StoreError::Unavailable);
            }
            let removed = self.objects().remove(key.as_str());
            if let Some((bytes, _)) = removed {
                assert_eq!(u64::try_from(bytes.len()).unwrap(), size);
            }
            Ok(())
        })
    }

    fn recount<'a>(
        &'a self,
        folders: &'a [ObjectKey],
    ) -> PortFuture<'a, Result<Vec<DatedEntry>, StoreError>> {
        Box::pin(async {
            self.listed.fetch_add(1, Ordering::SeqCst);
            self.answer().await?;
            if self.refuses_listings.load(Ordering::SeqCst) {
                return Err(StoreError::Unavailable);
            }
            let objects = self.objects();
            let entries = objects
                .iter()
                .map(|(name, (bytes, written_at))| DatedEntry {
                    key: ObjectKey::new(name).unwrap(),
                    size: u64::try_from(bytes.len()).unwrap(),
                    written_at: *written_at,
                });
            Ok(entries
                .filter(|entry| folders.iter().any(|folder| entry.key.is_under(folder)))
                .collect())
        })
    }
}
