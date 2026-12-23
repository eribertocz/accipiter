//! The test cache: the results of a replica in memory, without a cap, and what the core did with
//! them.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use accipiter_ports::{
    AdoptedPublication, AuditEvent, CacheAdministration, CacheMark, CacheUsage, CachedResult,
    DataVersions, GatheredBatch, MemoryHold, PortFuture, PurgeFailure, PurgeRange, Purged,
    ReadVersions, ResultCache, ResultFacts, ResultGathering, ResultKey,
};
use arrow::array::RecordBatch;

use super::{Pace, TestAudit};

/// What the cache and its gatherings share.
#[derive(Default)]
struct Kept {
    entries: Mutex<BTreeMap<ResultKey, (DataVersions, Arc<CachedResult>)>>,
    /// The batches of a result over which its gathering is dropped.
    most_batches: Mutex<Option<usize>>,
    /// The batches that are held.
    held: Arc<AtomicUsize>,
    /// The batches gathered since the start.
    gathered: AtomicUsize,
}

/// A cache of one replica.
pub struct TestCache {
    kept: Arc<Kept>,
    pub on: AtomicBool,
    /// Whether every read of an entry fails, which is a miss (REC-7.4).
    pub failing: AtomicBool,
    pub lookups: AtomicUsize,
    pub pinned: Mutex<Vec<String>>,
    /// The mark given now, and the least an execution must have begun at to be shared.
    pub mark: AtomicU64,
    pub least_mark: AtomicU64,
    /// What the executions that a request could have shared read.
    pub shareable: Mutex<Vec<ReadVersions>>,
    /// The time a lookup takes.
    pub pace: Pace,
}

impl Default for TestCache {
    fn default() -> Self {
        Self {
            kept: Arc::default(),
            on: AtomicBool::new(true),
            failing: AtomicBool::new(false),
            lookups: AtomicUsize::new(0),
            pinned: Mutex::default(),
            mark: AtomicU64::new(0),
            least_mark: AtomicU64::new(0),
            shareable: Mutex::default(),
            pace: Pace::default(),
        }
    }
}

impl TestCache {
    /// The keys stored, each with its versions as `table=token`.
    pub fn stored(&self) -> Vec<(ResultKey, Vec<String>)> {
        let entries = self.kept.entries.lock().unwrap();
        let entries = entries.iter().map(|(key, (versions, _))| {
            let versions = versions.as_slice().iter();
            let texts = versions.map(|version| format!("{}={}", version.table, version.token));
            (key.clone(), texts.collect())
        });
        entries.collect()
    }

    /// Removes every entry.
    pub fn clear(&self) {
        self.kept.entries.lock().unwrap().clear();
    }

    /// Drops the gathering of every result of more than `batches` batches.
    pub fn gather_at_most(&self, batches: usize) {
        *self.kept.most_batches.lock().unwrap() = Some(batches);
    }

    /// The batches that somebody holds, the entries included.
    pub fn held(&self) -> usize {
        self.kept.held.load(Ordering::SeqCst)
    }

    /// The batches gathered since the start.
    pub fn gathered(&self) -> usize {
        self.kept.gathered.load(Ordering::SeqCst)
    }
}

impl ResultCache for TestCache {
    fn is_on(&self) -> bool {
        self.on.load(Ordering::SeqCst)
    }

    fn pinned(&self, publication: &AdoptedPublication) {
        let manifest = publication.manifest_id().as_str().to_owned();
        self.pinned.lock().unwrap().push(manifest);
    }

    fn find<'a>(&'a self, key: &'a ResultKey) -> PortFuture<'a, Option<Arc<CachedResult>>> {
        self.pace.pass();
        self.lookups.fetch_add(1, Ordering::SeqCst);
        Box::pin(std::future::ready(ResultCache::held(self, key)))
    }

    fn held(&self, key: &ResultKey) -> Option<Arc<CachedResult>> {
        if self.failing.load(Ordering::SeqCst) {
            return None;
        }
        let entries = self.kept.entries.lock().unwrap();
        entries.get(key).map(|(_, result)| Arc::clone(result))
    }

    fn gather(&self, key: &ResultKey, versions: Option<DataVersions>) -> Box<dyn ResultGathering> {
        Box::new(TestGathering {
            kept: Arc::clone(&self.kept),
            key: key.clone(),
            versions: versions.filter(|_| self.is_on()),
            batches: Some(Vec::new()),
        })
    }

    fn mark(&self) -> CacheMark {
        CacheMark {
            number: self.mark.load(Ordering::SeqCst),
            began: None,
        }
    }

    fn may_share(&self, reads: &ReadVersions, began: CacheMark) -> bool {
        self.shareable.lock().unwrap().push(reads.clone());
        began.number >= self.least_mark.load(Ordering::SeqCst)
    }
}

struct TestGathering {
    kept: Arc<Kept>,
    key: ResultKey,
    versions: Option<DataVersions>,
    batches: Option<Vec<GatheredBatch>>,
}

/// One batch held.
struct OneHeld(Arc<AtomicUsize>);

impl Drop for OneHeld {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl ResultGathering for TestGathering {
    fn add(&mut self, batch: &RecordBatch, bytes: u64) -> Option<GatheredBatch> {
        let batches = self.batches.as_mut()?;
        let most = *self.kept.most_batches.lock().unwrap();
        if most.is_some_and(|most| batches.len() >= most) {
            self.batches = None;
            return None;
        }
        self.kept.held.fetch_add(1, Ordering::SeqCst);
        self.kept.gathered.fetch_add(1, Ordering::SeqCst);
        let gathered = GatheredBatch {
            batch: batch.clone(),
            bytes,
            hold: MemoryHold::new(OneHeld(Arc::clone(&self.kept.held))),
        };
        batches.push(gathered.clone());
        Some(gathered)
    }

    fn finish(self: Box<Self>, facts: ResultFacts) -> Option<Arc<CachedResult>> {
        let result = Arc::new(CachedResult {
            facts,
            batches: self.batches?,
        });
        if let Some(versions) = self.versions {
            let entry = (versions, Arc::clone(&result));
            self.kept.entries.lock().unwrap().insert(self.key, entry);
        }
        Some(result)
    }
}

/// The administration of a cache, as the test sets it: what it was asked, with the start records
/// that were confirmed before.
pub struct TestCacheAdministration {
    pub audit: Arc<TestAudit>,
    pub usage: Mutex<Option<CacheUsage>>,
    pub answer: Mutex<Result<Purged, PurgeFailure>>,
    pub purges: Mutex<Vec<(PurgeRange, usize)>>,
}

impl TestCacheAdministration {
    pub fn new(audit: Arc<TestAudit>) -> Self {
        Self {
            audit,
            usage: Mutex::default(),
            answer: Mutex::new(Err(PurgeFailure::Unavailable)),
            purges: Mutex::default(),
        }
    }
}

impl CacheAdministration for TestCacheAdministration {
    fn usage(&self) -> Option<CacheUsage> {
        self.usage.lock().unwrap().clone()
    }

    fn purge<'a>(&'a self, range: &'a PurgeRange) -> PortFuture<'a, Result<Purged, PurgeFailure>> {
        let events = self.audit.events();
        let starts = events
            .iter()
            .filter(|event| matches!(event, AuditEvent::AdminStart(_)));
        self.purges
            .lock()
            .unwrap()
            .push((range.clone(), starts.count()));
        Box::pin(std::future::ready(self.answer.lock().unwrap().clone()))
    }
}
