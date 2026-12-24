//! Replicas over one shared tier.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use accipiter_cache::{
    CacheKey, CacheSizes, ReplicaCache, SharedParts, SharedSettings, SharedTier,
};
use accipiter_ports::{
    ByteSize, CacheMonitor, PortFuture, Randomness, RandomnessError, ResultCache, SeededRandomness,
    TestClock,
};
use arrow::array::RecordBatch;

use super::events::Events;
use super::store::MemoryStore;
use super::{MIB, at, batch, key, store, versions};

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
        Box::pin(async {
            self.0.fetch_add(1, Ordering::SeqCst);
        })
    }
}

/// How a replica is configured.
#[derive(Clone, Copy)]
pub struct Replica {
    pub encryption: u8,
    pub max_entry: u64,
    pub max_memory: u64,
    pub max_bytes: u64,
    pub max_entries: u64,
    /// Whether its source of random bytes gives none.
    pub without_randomness: bool,
}

/// A source that gives no random bytes.
struct NoRandomness;

impl Randomness for NoRandomness {
    fn fill(&self, _buffer: &mut [u8]) -> Result<(), RandomnessError> {
        Err(RandomnessError)
    }
}

impl Default for Replica {
    fn default() -> Self {
        Self {
            encryption: 1,
            max_entry: MIB,
            max_memory: 64 * MIB,
            max_bytes: 1 << 30,
            max_entries: 100_000,
            without_randomness: false,
        }
    }
}

/// The work place that the replicas of a test share.
pub struct Installation {
    pub clock: Arc<TestClock>,
    pub store: Arc<MemoryStore>,
    pub corrupt: Arc<Corrupt>,
    replicas: AtomicU64,
}

impl Installation {
    /// An empty work place on 28 November 2026.
    pub fn new() -> Self {
        let clock = Arc::new(TestClock::new(at(1_795_824_000)));
        Self {
            store: MemoryStore::new(Arc::clone(&clock)),
            clock,
            corrupt: Arc::default(),
            replicas: AtomicU64::new(0),
        }
    }

    /// One more replica, with nothing in memory.
    pub fn replica(&self) -> ReplicaCache {
        self.replica_of(Replica::default())
    }

    /// As [`Self::replica`], of the configuration `replica`.
    pub fn replica_of(&self, replica: Replica) -> ReplicaCache {
        let sizes = CacheSizes {
            max_entry: ByteSize::new(replica.max_entry),
            max_memory: ByteSize::new(replica.max_memory),
        };
        let (settings, parts) = self.tier_of(replica, Arc::clone(&self.clock));
        ReplicaCache::with_shared(sizes, settings, parts)
    }

    /// The shared tier of a replica of the configuration `replica`, by `clock`.
    pub fn tier_of(
        &self,
        replica: Replica,
        clock: Arc<TestClock>,
    ) -> (SharedSettings, SharedParts) {
        let settings = SharedSettings {
            max_bytes: ByteSize::new(replica.max_bytes),
            max_entries: replica.max_entries,
            lookup_timeout: Duration::from_millis(50),
            read_timeout: Duration::from_secs(2),
        };
        let number = self.replicas.fetch_add(1, Ordering::SeqCst);
        let randomness: Arc<dyn Randomness> = if replica.without_randomness {
            Arc::new(NoRandomness)
        } else {
            Arc::new(SeededRandomness::new(number))
        };
        let parts = SharedParts {
            store: Arc::clone(&self.store) as _,
            key: CacheKey::new(&[replica.encryption; 32]).unwrap(),
            clock,
            randomness,
            monitor: Arc::clone(&self.corrupt) as _,
            engine_versions: vec![key("k").partition.engine_version],
        };
        (settings, parts)
    }

    /// Stores `rows` under `name` from a new replica, and waits until it is in the shared tier.
    pub async fn stored(&self, name: &str, rows: i64) -> Vec<RecordBatch> {
        let batches = vec![batch(0, rows), batch(rows, 7)];
        let sales = versions(&[("secret.table", "secret-token")]);
        let writer = self.replica_of(Replica {
            max_entry: 8 * MIB,
            ..Replica::default()
        });
        store(&writer, &key(name), sales, &batches).unwrap();
        settle().await;
        batches
    }

    /// The name of the only object of the shared tier.
    pub fn only_name(&self) -> String {
        let names = self.store.names();
        assert_eq!(names.len(), 1, "{names:?}");
        names[0].clone()
    }
}

/// The shared tier of `cache`.
pub fn tier(cache: &ReplicaCache) -> &Arc<SharedTier> {
    cache.shared().unwrap()
}

/// The batches `cache` finds under `name`.
pub async fn found(cache: &ReplicaCache, name: &str) -> Option<Vec<RecordBatch>> {
    let found = cache.find(&key(name)).await?;
    let batches = found.batches.iter();
    Some(batches.map(|kept| kept.batch.clone()).collect())
}

/// Lets everything in the background end, if it needs less than ten seconds.
pub async fn settle() {
    tokio::time::sleep(Duration::from_secs(10)).await;
}

/// Runs `test` where time passes only when nothing else can be done.
///
/// Its thread listens even when `test` reads no event: while only one subscriber is alive,
/// `tracing` asks that of the thread that first reaches a call whether anyone listens to it, and
/// keeps a `never` for the threads of the other tests too.
pub fn run<T>(test: impl Future<Output = T>) -> T {
    let _listening = tracing::subscriber::set_default(Events::default());
    paused().block_on(test)
}

/// A runtime where time passes only when nothing else can be done.
pub fn paused() -> tokio::runtime::Runtime {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build();
    runtime.unwrap()
}
