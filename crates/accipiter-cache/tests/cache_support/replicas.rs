//! Several replicas over one durable place and one Mergus catalog, both in memory, which a test
//! makes fail for all of them or for one.

use std::collections::BTreeMap;
use std::future::{Future, ready};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use accipiter_cache::{CacheKeeper, CacheSizes, ReplicaCache};
use accipiter_ports::{
    ByteSize, CacheAdministration, CachedResult, CatalogUnread, ConditionalWrite, DataVersion,
    ManifestId, ObjectEntry, ObjectKey, ObjectStore, PortFuture, PublicationVersions, PurgeFailure,
    PurgeRange, Purged, ResultCache, StoreError, StoredObject, TestClock, Version, Withdrawal,
    WithdrawalWatch,
};

use super::shared::{self, Installation};
use super::store::MemoryStore;
use super::{MIB, batch, key, store, versions};

/// How often the replicas read the pointer.
pub const INTERVAL: Duration = Duration::from_secs(30);

/// What `future` gives; nothing in these tests waits.
pub fn now<F: Future>(future: F) -> F::Output {
    let mut context = Context::from_waker(Waker::noop());
    match pin!(future).poll(&mut context) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("nothing waits in memory"),
    }
}

/// The durable place that the replicas share.
#[derive(Default)]
pub struct Durable {
    objects: Mutex<BTreeMap<ObjectKey, Vec<u8>>>,
    pub reads: AtomicUsize,
    /// What another replica writes right before the next object, under the same key.
    pub rival: Mutex<Option<String>>,
}

impl Durable {
    /// The keys of the objects.
    pub fn keys(&self) -> Vec<String> {
        let objects = self.objects.lock().unwrap();
        objects.keys().map(|key| key.as_str().to_owned()).collect()
    }

    /// The text of the object at `key`.
    pub fn text(&self, key: &str) -> String {
        let objects = self.objects.lock().unwrap();
        let bytes = objects.get(&ObjectKey::new(key).unwrap()).unwrap();
        String::from_utf8(bytes.clone()).unwrap()
    }

    /// Writes `text` at `key`, over what is there.
    pub fn put(&self, key: &str, text: &str) {
        let key = ObjectKey::new(key).unwrap();
        let mut objects = self.objects.lock().unwrap();
        objects.insert(key, text.as_bytes().to_vec());
    }
}

/// The durable place as one replica reaches it.
#[derive(Clone)]
pub struct Reached {
    durable: Arc<Durable>,
    fails: Arc<AtomicBool>,
}

impl Reached {
    /// The place `durable`, which answers.
    pub fn to(durable: &Arc<Durable>) -> Self {
        Self {
            durable: Arc::clone(durable),
            fails: Arc::default(),
        }
    }

    fn answer<T>(
        &self,
        answer: impl FnOnce(&mut BTreeMap<ObjectKey, Vec<u8>>) -> T,
    ) -> Result<T, StoreError> {
        if self.fails.load(Ordering::SeqCst) {
            return Err(StoreError::Unavailable);
        }
        Ok(answer(&mut self.durable.objects.lock().unwrap()))
    }
}

impl ObjectStore for Reached {
    fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        let rival = self.durable.rival.lock().unwrap().take();
        ready(self.answer(|objects| {
            if let Some(rival) = rival {
                objects.insert(key.clone(), rival.into_bytes());
            }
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
        self.durable.reads.fetch_add(1, Ordering::SeqCst);
        ready(self.answer(|objects| {
            objects.get(key).map(|bytes| StoredObject {
                bytes: bytes.clone(),
                version: Version::new(None, None),
            })
        }))
    }

    fn list(
        &self,
        prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StoreError>> + Send {
        let folder = prefix.map_or_else(String::new, |prefix| format!("{}/", prefix.as_str()));
        ready(self.answer(|objects| {
            let keys = objects
                .keys()
                .filter(|key| key.as_str().starts_with(&folder));
            keys.map(|key| ObjectEntry {
                key: key.clone(),
                size: 0,
            })
            .collect()
        }))
    }
}

/// The Mergus catalog: what each publication introduced, and which are withdrawn.
#[derive(Default)]
pub struct Catalog {
    pub introduced: Mutex<BTreeMap<ManifestId, Vec<DataVersion>>>,
    pub withdrawn: Mutex<Vec<ManifestId>>,
    pub fails: AtomicBool,
    /// Whether only the manifests fail.
    pub manifests_fail: AtomicBool,
}

impl Catalog {
    /// Publishes `digit`, which introduced `versions`.
    pub fn publish(&self, digit: char, versions: Vec<DataVersion>) {
        let mut introduced = self.introduced.lock().unwrap();
        introduced.insert(manifest(digit), versions);
    }

    /// Marks `digit` as withdrawn.
    pub fn withdraw(&self, digit: char) {
        self.withdrawn.lock().unwrap().push(manifest(digit));
    }
}

impl PublicationVersions for Catalog {
    fn withdrawn(&self) -> PortFuture<'_, Result<Vec<ManifestId>, CatalogUnread>> {
        let fails = self.fails.load(Ordering::SeqCst);
        let withdrawn = self.withdrawn.lock().unwrap().clone();
        Box::pin(ready(if fails {
            Err(CatalogUnread)
        } else {
            Ok(withdrawn)
        }))
    }

    fn introduced<'a>(
        &'a self,
        manifest_id: &'a ManifestId,
    ) -> PortFuture<'a, Result<Option<Vec<DataVersion>>, CatalogUnread>> {
        let fails = [&self.fails, &self.manifests_fail];
        let fails = fails.iter().any(|fails| fails.load(Ordering::SeqCst));
        let introduced = self.introduced.lock().unwrap().get(manifest_id).cloned();
        Box::pin(ready(if fails {
            Err(CatalogUnread)
        } else {
            Ok(introduced)
        }))
    }
}

/// The publication `digit`.
pub fn manifest(digit: char) -> ManifestId {
    ManifestId::new(&digit.to_string().repeat(32)).unwrap()
}

/// The range of the table `table`.
pub fn table(table: &str) -> PurgeRange {
    PurgeRange::Table(table.to_owned())
}

/// One replica.
pub struct Replica {
    pub clock: Arc<TestClock>,
    pub cache: Arc<ReplicaCache>,
    pub keeper: CacheKeeper<Reached>,
    /// Whether the replica does not reach the durable place.
    pub durable_fails: Arc<AtomicBool>,
}

impl Replica {
    /// A replica that starts at `clock`, and was told of nothing yet.
    pub fn start(durable: &Arc<Durable>, catalog: &Arc<Catalog>, clock: Arc<TestClock>) -> Self {
        let sizes = CacheSizes {
            max_entry: ByteSize::new(MIB),
            max_memory: ByteSize::new(256 * MIB),
        };
        Self::of(Some(sizes), durable, catalog, clock)
    }

    /// As [`Self::start`], with a cache of `sizes` or none.
    pub fn of(
        sizes: Option<CacheSizes>,
        durable: &Arc<Durable>,
        catalog: &Arc<Catalog>,
        clock: Arc<TestClock>,
    ) -> Self {
        let cache = ReplicaCache::told_every(INTERVAL, sizes, Arc::clone(&clock) as _);
        let (cache, fails) = (Arc::new(cache), Arc::<AtomicBool>::default());
        let reached = Reached {
            durable: Arc::clone(durable),
            fails: Arc::clone(&fails),
        };
        let publications = Arc::clone(catalog) as _;
        let time = Arc::clone(&clock) as _;
        let keeper = CacheKeeper::new(Arc::clone(&cache), reached, publications, INTERVAL, time);
        Self {
            clock,
            cache,
            keeper,
            durable_fails: fails,
        }
    }

    /// Tells the replica of the withdrawals and of the purges, as each read of the pointer does.
    pub fn refresh(&self) -> Vec<Withdrawal> {
        now(self.keeper.refresh())
    }

    pub fn purge(&self, range: &PurgeRange) -> Result<Purged, PurgeFailure> {
        now(self.keeper.purge(range))
    }

    /// Stores a small result under `name`, of `pairs`.
    pub fn store(&self, name: &str, pairs: &[(&str, &str)]) {
        let rows = [batch(0, 1)];
        store(&self.cache, &key(name), versions(pairs), &rows).unwrap();
    }

    pub fn find(&self, name: &str) -> Option<Arc<CachedResult>> {
        now(self.cache.find(&key(name)))
    }

    /// Those of `names` that are found.
    pub fn found<'a>(&self, names: &[&'a str]) -> Vec<&'a str> {
        let found = names.iter().filter(|name| self.find(name).is_some());
        found.copied().collect()
    }
}

/// `count` replicas that were told once, their durable place and their catalog.
pub struct World {
    /// The work place, for replicas with the shared tier.
    pub installation: Option<Installation>,
    pub durable: Arc<Durable>,
    pub catalog: Arc<Catalog>,
    pub replicas: Vec<Replica>,
}

impl World {
    pub fn of(count: usize) -> Self {
        Self::with(count, None)
    }

    /// As [`Self::of`], over one shared tier.
    pub fn sharing(count: usize) -> Self {
        Self::with(count, Some(Installation::new()))
    }

    fn with(count: usize, installation: Option<Installation>) -> Self {
        let mut world = Self {
            installation,
            durable: Arc::default(),
            catalog: Arc::default(),
            replicas: Vec::new(),
        };
        for _ in 0..count {
            let replica = world.start(super::clock());
            assert_eq!(replica.refresh(), []);
            world.replicas.push(replica);
        }
        world
    }

    /// One more replica, which starts at `clock` and was told of nothing yet.
    pub fn start(&self, clock: Arc<TestClock>) -> Replica {
        let replica = Replica::start(&self.durable, &self.catalog, Arc::clone(&clock));
        if let Some(installation) = &self.installation {
            let (settings, parts) = installation.tier_of(shared::Replica::default(), clock);
            replica.keeper.share(settings, parts);
        }
        replica
    }

    /// The work place of the shared tier.
    pub fn store(&self) -> &MemoryStore {
        &self.installation.as_ref().unwrap().store
    }

    /// Publishes `digit`, which introduced `introduced`.
    pub fn publish(&self, digit: char, introduced: &[(&str, &str)]) {
        let introduced = versions(introduced).as_slice().to_vec();
        self.catalog.publish(digit, introduced);
    }
}
