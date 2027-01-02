//! The jobs: queries that run in the lane `background`, whose result waits in the work place to
//! be collected (JOB-1 to JOB-4).
//!
//! Every replica sees the same jobs in the store ([`JobStore`]) and takes them from there; what
//! one knows of the others it learns only from it. A job runs as the query of a client whose
//! client is the store ([`running`]), with its records and its receipt.

mod batch;
mod board;
mod claim;
mod collection;
mod creation;
mod document;
mod files;
mod moving;
mod pages;
mod renewing;
mod running;
pub mod settings;
mod status;
mod storing;
mod taking;
mod upkeep;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::{
    Clock, ExportFormat, JobPhase, JobPlace, JobStore, JobWork, Lane, UtcTimestamp,
};
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;

use super::{QueryPath, Received};
use board::Board;
pub use collection::{Collected, Collecting};
pub(super) use moving::{Departure, Moved};
pub use pages::PageSet;
use settings::JobSettings;
pub use status::JobCancellation;
pub(super) use storing::StoredParts;
pub use taking::FirstPage;
pub(super) use taking::PageRows;

/// The lane whose worker processes run the jobs (LIM-2.1).
const BACKGROUND: &str = "background";

/// The jobs as this replica sees them.
pub(super) struct Jobs {
    pub(super) store: Arc<dyn JobStore>,
    settings: JobSettings,
    pub(in crate::query) clock: Arc<dyn Clock>,
    /// What the store said of each job, when it was last read.
    board: Board,
    /// The jobs this replica runs, and where.
    own: watch::Sender<BTreeMap<RequestId, JobPlace>>,
    /// Woken when a job may be taken: one was created or one ended here.
    work: Notify,
    /// Told whenever this replica writes a state.
    changed: watch::Sender<u64>,
    /// Held while a job is created, so that two at once do not pass a limit.
    creating: tokio::sync::Mutex<()>,
    stopping: watch::Sender<bool>,
    /// The tasks that look at the queue and remove what is past its time.
    tasks: Mutex<Option<Tasks>>,
}

/// What a replica does all the time for the jobs.
struct Tasks {
    looking: JoinHandle<()>,
    passing: JoinHandle<()>,
}

impl Jobs {
    fn new(store: Arc<dyn JobStore>, settings: &JobSettings, clock: Arc<dyn Clock>) -> Self {
        Self {
            store,
            settings: *settings,
            clock,
            board: Board::default(),
            own: watch::Sender::new(BTreeMap::new()),
            work: Notify::new(),
            changed: watch::Sender::new(0),
            creating: tokio::sync::Mutex::new(()),
            stopping: watch::Sender::new(false),
            tasks: Mutex::default(),
        }
    }

    /// Whether this replica has a worker process free and may take one more job.
    fn is_free(&self) -> bool {
        let own = self.own.borrow();
        let running = own.values().filter(|it| **it == JobPlace::Background);
        let running = u64::try_from(running.count()).unwrap_or(u64::MAX);
        running < self.settings.workers && !*self.stopping.borrow()
    }

    /// Whether the queue of the lane `background` has room for one more job (JOB-2.2b).
    fn has_queue_room(&self) -> bool {
        let queued = board::queue(&self.board.records()).len();
        u64::try_from(queued).is_ok_and(|queued| queued < self.settings.queue_length)
    }

    /// When the result of a job of `work` created at `created_at` expires, if it ended or was last
    /// used now (JOB-3.4, JOB-6.6, API-5.4).
    fn expiry(&self, work: JobWork, created_at: UtcTimestamp) -> UtcTimestamp {
        let now = self.clock.now_utc();
        let JobSettings { exports, pages, .. } = &self.settings;
        match work {
            JobWork::Query => after(now, self.settings.result_ttl),
            JobWork::Export(_) => after(now, exports.file_ttl),
            JobWork::Batch => after(now, self.settings.batches.result_ttl),
            JobWork::Pages(_) => after(now, pages.idle_ttl).min(after(created_at, pages.max_ttl)),
        }
    }

    fn tasks(&self) -> MutexGuard<'_, Option<Tasks>> {
        self.tasks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends the job `job_id`, whose result is stored, because of `code`: its parts are removed and
    /// a collection answers `code` from now on. Whoever reads them loses them.
    pub(super) async fn withdraw_result(&self, job_id: RequestId, code: ErrorCode) {
        for _ in 0..ATTEMPTS {
            let Ok(Some(found)) = self.store.find(job_id).await else {
                return;
            };
            let JobPhase::Succeeded {
                started_at,
                finished_at,
                ..
            } = found.record.phase
            else {
                return;
            };
            let phase = JobPhase::Expired {
                started_at,
                finished_at,
                expired_at: self.clock.now_utc(),
                read_until: None,
                code,
            };
            if let Ok(true) = self.replace(&found, phase).await {
                // What cannot be removed now belongs to a job without a result: a later pass does.
                let _ = self.store.remove_result(job_id, found.record.runs).await;
                return;
            }
        }
    }

    /// Writes `phase` over the state `found`; whether nobody had changed it.
    async fn replace(
        &self,
        found: &accipiter_ports::FoundJob,
        phase: JobPhase,
    ) -> Result<bool, accipiter_ports::StoreError> {
        let record = accipiter_ports::JobRecord {
            phase,
            ..found.record.clone()
        };
        self.write(record, &found.version)
            .await
            .map(|written| written.is_some())
    }

    /// Writes `record` over the state at `expected` and tells who waits for it. A write whose
    /// answer did not come counts as written when the store has its record, so that what follows
    /// the change is not left undone.
    async fn write(
        &self,
        record: accipiter_ports::JobRecord,
        expected: &accipiter_ports::Version,
    ) -> Result<Option<accipiter_ports::Version>, accipiter_ports::StoreError> {
        let version = match self.store.update(&record, expected).await {
            Ok(version) => version,
            Err(error) => {
                let found = self.store.find(record.job_id).await?;
                let found = found.filter(|found| found.record == record);
                Some(found.ok_or(error)?.version)
            }
        };
        if let Some(version) = &version {
            self.saw(accipiter_ports::FoundJob {
                record,
                version: version.clone(),
            });
            self.changed
                .send_modify(|count| *count = count.wrapping_add(1));
        }
        Ok(version)
    }

    /// Keeps what the store says of a job.
    fn saw(&self, found: accipiter_ports::FoundJob) {
        self.board.put(found, self.clock.now_monotonic());
    }
}

/// How many times a change of a state starts again when somebody else changes it meanwhile.
const ATTEMPTS: u32 = 5;

/// The instant `time` after `at`.
fn after(at: UtcTimestamp, time: Duration) -> UtcTimestamp {
    let time = i128::try_from(time.as_nanos()).unwrap_or(i128::MAX);
    UtcTimestamp::from_unix_nanoseconds(at.unix_nanoseconds().saturating_add(time))
}

/// The lane `background`.
fn background() -> Lane {
    Lane::new(BACKGROUND.to_owned())
}

impl Received {
    /// The same request, of a door that answers it with a job when it becomes one (REC-8.4).
    #[must_use]
    pub fn taking_jobs(&self) -> Self {
        Self {
            takes_jobs: true,
            ..self.clone()
        }
    }
}

impl QueryPath {
    /// The same path, whose installation offers jobs, kept in `store` (JOB-1.6).
    #[must_use]
    pub fn with_jobs(mut self, store: Arc<dyn JobStore>, settings: JobSettings) -> Self {
        let clock = Arc::clone(&self.components.clock);
        self.jobs = Some(Arc::new(Jobs::new(store, &settings, clock)));
        self
    }

    /// Whether this installation offers the exports to `format` (JOB-5.2).
    #[must_use]
    pub fn offers_exports_to(&self, format: ExportFormat) -> bool {
        self.jobs.as_ref().is_some_and(|jobs| match format {
            ExportFormat::Parquet => jobs.settings.exports.parquet,
            ExportFormat::Arrow => jobs.settings.exports.arrow,
        })
    }

    /// The most rows of a page (JOB-6.4); none without jobs.
    #[must_use]
    pub fn max_page_rows(&self) -> u64 {
        let jobs = self.jobs.as_ref();
        jobs.map_or(0, |jobs| jobs.settings.pages.max_page_rows)
    }

    /// The most requests of a batch (API-5.1); none without jobs.
    #[must_use]
    pub fn max_batch_requests(&self) -> usize {
        let jobs = self.jobs.as_ref();
        jobs.map_or(0, |jobs| jobs.settings.batches.max_requests)
    }

    /// Whether this installation offers jobs (JOB-1.6).
    #[must_use]
    pub const fn offers_jobs(&self) -> bool {
        self.jobs.is_some()
    }

    /// Begins to take the jobs of the queue and to remove what is past its time (JOB-2.2a,
    /// JOB-3.4), until [`QueryPath::stop_jobs`]. Without jobs it does nothing.
    pub fn start_jobs(self: &Arc<Self>) {
        let Some(jobs) = &self.jobs else {
            return;
        };
        let looking = tokio::spawn(upkeep::look(Arc::clone(self), Arc::clone(jobs)));
        let passing = tokio::spawn(upkeep::remove(Arc::clone(self), Arc::clone(jobs)));
        *jobs.tasks() = Some(Tasks { looking, passing });
    }

    /// Takes no more jobs and returns to the queue those that run here, which does not count as
    /// an interruption (JOB-2.3a). It ends once their states are written.
    pub async fn stop_jobs(&self) {
        let Some(jobs) = &self.jobs else {
            return;
        };
        jobs.stopping.send_replace(true);
        let tasks = jobs.tasks().take();
        if let Some(Tasks { looking, passing }) = tasks {
            passing.abort();
            let _ = looking.await;
        }
        let _ = jobs.own.subscribe().wait_for(BTreeMap::is_empty).await;
    }
}
