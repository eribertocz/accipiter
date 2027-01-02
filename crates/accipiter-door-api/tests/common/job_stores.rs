//! Test implementations of the store of the jobs and of that of the idempotency keys, in memory,
//! which several replicas may share. The tests of the core use them too.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_core::interfaces::{
    Claimed, FoundJob, IdempotencyKeys, JobPhase, JobRecord, JobRequest, JobStore, KeptKey,
    KeyClaim, KeyOwner, KeyStage, PortFuture, StoreError, Version,
};
use accipiter_core::{
    BatchSettings, ExportSettings, JobSettings, JobTimes, PageSettings, UtcTimestamp,
};

/// How long a result is kept in the tests.
pub const WITHIN: Duration = Duration::from_hours(1);

/// Jobs with room for everything, looked at without delay. What waits for the time that passes
/// reads the test clock.
pub const JOBS: JobSettings = JobSettings {
    result_ttl: WITHIN,
    max_concurrent_per_user: 4,
    max_stored_bytes_per_user: 1 << 30,
    max_stored_bytes_total: 1 << 30,
    requeue_on_interruption: 1,
    status_wait_max: Duration::from_secs(30),
    workers: 2,
    queue_length: 200,
    queue_wait: Duration::from_hours(1),
    exports: ExportSettings {
        parquet: true,
        arrow: true,
        max_rows: 1 << 30,
        max_bytes: 1 << 30,
        file_ttl: WITHIN,
    },
    pages: PageSettings {
        max_page_rows: 10_000,
        idle_ttl: Duration::from_mins(30),
        max_ttl: Duration::from_hours(4),
    },
    batches: BatchSettings {
        max_requests: 50,
        result_ttl: Duration::from_mins(5),
    },
    one_replica: false,
    times: JobTimes {
        look: Duration::from_millis(5),
        renew: Duration::from_millis(20),
        interrupted_after: Duration::from_mins(1),
        lost_after: Duration::from_secs(30),
        pass: Duration::from_millis(10),
    },
};

/// The parts of a result, by job, run and number.
type Parts = BTreeMap<(RequestId, u32, u64), Vec<u8>>;

/// A job, the request it keeps and its version.
type Kept = (JobRecord, Option<JobRequest>, u64);

/// The jobs, in memory.
#[derive(Default)]
pub struct MemoryJobs {
    pub jobs: Mutex<BTreeMap<RequestId, Kept>>,
    pub parts: Mutex<Parts>,
    versions: AtomicU64,
    pub unavailable: AtomicBool,
    /// Whether the store has no room for a part.
    pub full: AtomicBool,
    /// Whether the next state is written and its answer is lost.
    pub answer_lost: AtomicBool,
    /// Whether the next state is written and its answer takes too long.
    pub answer_late: AtomicBool,
    /// Whether somebody else always changes a state first.
    pub contended: AtomicBool,
    /// Whether the parts cannot be read nor written.
    pub parts_unavailable: AtomicBool,
    /// Whether the requests of the jobs are no longer there.
    pub without_requests: AtomicBool,
    /// The jobs that another key sealed, which this replica cannot read.
    pub unreadable: Mutex<BTreeSet<RequestId>>,
}

fn version(number: u64) -> Version {
    Version::new(Some(number.to_string()), None)
}

impl MemoryJobs {
    fn answers(&self) -> Result<(), StoreError> {
        if self.unavailable.load(Ordering::SeqCst) {
            return Err(StoreError::Unavailable);
        }
        Ok(())
    }

    fn next(&self) -> u64 {
        self.versions.fetch_add(1, Ordering::SeqCst)
    }

    /// Writes `record` as the version `next` over the state at `expected`.
    fn replace(
        &self,
        record: &JobRecord,
        expected: &Version,
        next: u64,
    ) -> Result<Option<Version>, StoreError> {
        let mut jobs = self.jobs.lock().unwrap();
        let Some(job) = jobs.get_mut(&record.job_id) else {
            return Ok(None);
        };
        if self.contended.load(Ordering::SeqCst) {
            return Ok(None);
        }
        if version(job.2) != *expected {
            return Ok(None);
        }
        (job.0, job.2) = (record.clone(), next);
        if self.answer_lost.swap(false, Ordering::SeqCst) {
            return Err(StoreError::Unavailable);
        }
        Ok(Some(version(next)))
    }

    /// The state of the job `job_id`.
    pub fn phase(&self, job_id: RequestId) -> JobPhase {
        self.jobs.lock().unwrap()[&job_id].0.phase.clone()
    }

    /// Writes `phase` in the place of the state of `job_id`, as another replica would.
    pub fn set(&self, job_id: RequestId, phase: JobPhase) {
        let next = self.next();
        let mut jobs = self.jobs.lock().unwrap();
        let job = jobs.get_mut(&job_id).unwrap();
        (job.0.phase, job.2) = (phase, next);
    }

    /// The name of the state of `job_id`, as a client reads it.
    pub fn state(&self, job_id: RequestId) -> String {
        let state = self.phase(job_id).state();
        let state = serde_json::to_value(state).unwrap();
        state.as_str().unwrap().to_owned()
    }
}

impl JobStore for MemoryJobs {
    fn create<'a>(
        &'a self,
        record: &'a JobRecord,
        request: Option<&'a JobRequest>,
    ) -> PortFuture<'a, Result<Version, StoreError>> {
        Box::pin(async move {
            self.answers()?;
            if self.full.load(Ordering::SeqCst) {
                return Err(StoreError::Full);
            }
            let next = self.next();
            let job = (record.clone(), request.cloned(), next);
            self.jobs.lock().unwrap().insert(record.job_id, job);
            Ok(version(next))
        })
    }

    fn list(&self) -> PortFuture<'_, Result<Vec<RequestId>, StoreError>> {
        Box::pin(async {
            self.answers()?;
            Ok(self.jobs.lock().unwrap().keys().copied().collect())
        })
    }

    fn find(&self, job_id: RequestId) -> PortFuture<'_, Result<Option<FoundJob>, StoreError>> {
        Box::pin(async move {
            self.answers()?;
            if self.unreadable.lock().unwrap().contains(&job_id) {
                return Ok(None);
            }
            let jobs = self.jobs.lock().unwrap();
            Ok(jobs.get(&job_id).map(|(record, _, number)| FoundJob {
                record: record.clone(),
                version: version(*number),
            }))
        })
    }

    fn request(&self, job_id: RequestId) -> PortFuture<'_, Result<Option<JobRequest>, StoreError>> {
        Box::pin(async move {
            self.answers()?;
            if self.without_requests.load(Ordering::SeqCst) {
                return Ok(None);
            }
            let jobs = self.jobs.lock().unwrap();
            Ok(jobs
                .get(&job_id)
                .and_then(|(_, request, _)| request.clone()))
        })
    }

    fn update<'a>(
        &'a self,
        record: &'a JobRecord,
        expected: &'a Version,
    ) -> PortFuture<'a, Result<Option<Version>, StoreError>> {
        Box::pin(async move {
            self.answers()?;
            let next = self.next();
            let is_late = self.answer_late.load(Ordering::SeqCst);
            let written = self.replace(record, expected, next)?;
            if is_late && written.is_some() && self.answer_late.swap(false, Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            Ok(written)
        })
    }

    fn write_part(
        &self,
        job_id: RequestId,
        run: u32,
        number: u64,
        part: Vec<u8>,
    ) -> PortFuture<'_, Result<(), StoreError>> {
        Box::pin(async move {
            self.answers()?;
            if self.full.load(Ordering::SeqCst) {
                return Err(StoreError::Full);
            }
            if self.parts_unavailable.load(Ordering::SeqCst) {
                return Err(StoreError::Unavailable);
            }
            let mut parts = self.parts.lock().unwrap();
            parts.insert((job_id, run, number), part);
            Ok(())
        })
    }

    fn read_part(
        &self,
        job_id: RequestId,
        run: u32,
        number: u64,
    ) -> PortFuture<'_, Result<Option<Vec<u8>>, StoreError>> {
        Box::pin(async move {
            self.answers()?;
            if self.parts_unavailable.load(Ordering::SeqCst) {
                return Err(StoreError::Unavailable);
            }
            let parts = self.parts.lock().unwrap();
            Ok(parts.get(&(job_id, run, number)).cloned())
        })
    }

    fn remove_result(&self, job_id: RequestId, run: u32) -> PortFuture<'_, Result<(), StoreError>> {
        Box::pin(async move {
            self.answers()?;
            let mut parts = self.parts.lock().unwrap();
            parts.retain(|(of, by, _), _| *of != job_id || *by > run);
            Ok(())
        })
    }

    fn remove(&self, job_id: RequestId) -> PortFuture<'_, Result<(), StoreError>> {
        Box::pin(async move {
            self.remove_result(job_id, u32::MAX).await?;
            self.jobs.lock().unwrap().remove(&job_id);
            Ok(())
        })
    }

    fn remove_strays<'a>(
        &'a self,
        _known: &'a BTreeSet<RequestId>,
        _before: UtcTimestamp,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        Box::pin(async { self.answers() })
    }
}

/// The idempotency keys, in memory: each with the content of its request and who holds it.
#[derive(Default)]
pub struct MemoryKeys {
    pub kept: Mutex<Vec<(KeyOwner, String, KeptKey, UtcTimestamp)>>,
    pub unavailable: AtomicBool,
}

impl MemoryKeys {
    fn answers(&self) -> Result<(), StoreError> {
        if self.unavailable.load(Ordering::SeqCst) {
            return Err(StoreError::Unavailable);
        }
        Ok(())
    }

    /// Who holds the only key kept.
    pub fn holder(&self) -> Option<KeptKey> {
        self.kept.lock().unwrap().first().map(|kept| kept.2)
    }
}

impl IdempotencyKeys for MemoryKeys {
    fn claim<'a>(&'a self, claim: &'a KeyClaim<'a>) -> PortFuture<'a, Result<Claimed, StoreError>> {
        Box::pin(async {
            // The other requests of the replica go on meanwhile, as with a true store.
            tokio::task::yield_now().await;
            self.answers()?;
            let mut kept = self.kept.lock().unwrap();
            if let Some((_, content, holder, _)) = kept.iter().find(|kept| kept.0 == *claim.key) {
                return Ok(if content == claim.content {
                    Claimed::Held(*holder)
                } else {
                    Claimed::Conflict
                });
            }
            let holder = KeptKey {
                request_id: claim.request_id,
                stage: KeyStage::InProgress,
            };
            let content = claim.content.to_owned();
            kept.push((claim.key.clone(), content, holder, claim.now));
            Ok(Claimed::First)
        })
    }

    fn take_over<'a>(
        &'a self,
        claim: &'a KeyClaim<'a>,
        holder: RequestId,
    ) -> PortFuture<'a, Result<bool, StoreError>> {
        Box::pin(async move {
            self.answers()?;
            let mut kept = self.kept.lock().unwrap();
            let found = kept
                .iter_mut()
                .find(|kept| kept.0 == *claim.key && kept.2.request_id == holder);
            let taken = found.map(|kept| {
                kept.2 = KeptKey {
                    request_id: claim.request_id,
                    stage: KeyStage::InProgress,
                };
            });
            Ok(taken.is_some())
        })
    }

    fn settle<'a>(
        &'a self,
        key: &'a KeyOwner,
        holder: RequestId,
        stage: Option<KeyStage>,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        Box::pin(async move {
            self.answers()?;
            let mut kept = self.kept.lock().unwrap();
            let is_held = |kept: &(KeyOwner, String, KeptKey, UtcTimestamp)| {
                kept.0 == *key && kept.2.request_id == holder
            };
            match stage {
                None => kept.retain(|kept| !is_held(kept)),
                Some(stage) => {
                    for held in kept.iter_mut().filter(|kept| is_held(kept)) {
                        held.2.stage = stage;
                    }
                }
            }
            Ok(())
        })
    }
}
