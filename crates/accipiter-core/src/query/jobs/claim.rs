//! A job that this replica runs: its state is written only while nobody else took the job, so
//! that a replica that lost it ends nothing (JOB-2.3a).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::{
    FoundJob, JobPhase, JobPlace, JobRecord, JobRequest, JobRun, JobWork, MonotonicInstant,
    StoreError, UtcTimestamp, Version,
};
use tokio::sync::Mutex;

use super::{Jobs, board};

/// Why a state was not written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NotWritten {
    /// Another replica has the job, or this one could not renew it for too long.
    Lost,
    /// The store did not answer; it can be written again.
    Unavailable,
}

/// The state of a job whose run begins at `started_at` in `place`.
const fn begun(started_at: UtcTimestamp, place: JobPlace) -> JobPhase {
    JobPhase::Running(JobRun {
        place,
        started_at,
        renewals: 0,
        rows: 0,
        stored_bytes: 0,
    })
}

/// The claim of one job.
pub(super) struct Claim {
    jobs: Arc<Jobs>,
    job_id: RequestId,
    work: JobWork,
    created_at: UtcTimestamp,
    /// The run of the job, among those of every replica.
    run: u32,
    started_at: UtcTimestamp,
    state: Mutex<State>,
    /// The rows that the run gave so far.
    rows: AtomicU64,
}

struct State {
    record: JobRecord,
    version: Version,
    written_at: MonotonicInstant,
    /// What the writes since then, whose answer did not come, would have left there.
    unanswered: Vec<JobRecord>,
}

impl Claim {
    /// Takes the queued job `found` to run it in `place`; `None` when another replica took it
    /// first (JOB-2.2a).
    pub(super) async fn take(
        jobs: &Arc<Jobs>,
        found: FoundJob,
        place: JobPlace,
    ) -> Result<Option<Self>, StoreError> {
        let started_at = jobs.clock.now_utc();
        let record = JobRecord {
            runs: found.record.runs.saturating_add(1),
            phase: begun(started_at, place),
            ..found.record
        };
        let written_at = jobs.clock.now_monotonic();
        let written = jobs.write(record.clone(), &found.version).await?;
        Ok(written.map(|version| Self::over(jobs, record, version, (started_at, written_at))))
    }

    /// Creates the job of `record`, which asks `request`, already running in the lane of its
    /// caller (JOB-6.2a).
    pub(super) async fn create(
        jobs: &Arc<Jobs>,
        record: JobRecord,
        request: &JobRequest,
    ) -> Result<Self, StoreError> {
        let started_at = jobs.clock.now_utc();
        let record = JobRecord {
            runs: 1,
            phase: begun(started_at, JobPlace::Caller),
            ..record
        };
        let written_at = jobs.clock.now_monotonic();
        let version = jobs.store.create(&record, Some(request)).await?;
        jobs.saw(FoundJob {
            record: record.clone(),
            version: version.clone(),
        });
        Ok(Self::over(jobs, record, version, (started_at, written_at)))
    }

    /// The claim of the job of `record`, written as `version`.
    fn over(
        jobs: &Arc<Jobs>,
        record: JobRecord,
        version: Version,
        (started_at, written_at): (UtcTimestamp, MonotonicInstant),
    ) -> Self {
        Self {
            jobs: Arc::clone(jobs),
            job_id: record.job_id,
            work: record.work,
            created_at: record.created_at,
            run: record.runs,
            started_at,
            state: Mutex::new(State {
                record,
                version,
                written_at,
                unanswered: Vec::new(),
            }),
            rows: AtomicU64::new(0),
        }
    }

    /// The job.
    pub(super) const fn job_id(&self) -> RequestId {
        self.job_id
    }

    /// What its result is for.
    pub(super) const fn work(&self) -> JobWork {
        self.work
    }

    /// When it was created.
    pub(super) const fn created_at(&self) -> UtcTimestamp {
        self.created_at
    }

    /// The job as this replica last wrote it.
    pub(super) async fn record(&self) -> JobRecord {
        self.state.lock().await.record.clone()
    }

    /// The run of the job.
    pub(super) const fn run(&self) -> u32 {
        self.run
    }

    /// When it started.
    pub(super) const fn started_at(&self) -> UtcTimestamp {
        self.started_at
    }

    /// Counts `rows` more rows, which the next renewal writes.
    pub(super) fn count_rows(&self, rows: u64) {
        self.rows.fetch_add(rows, Ordering::Relaxed);
    }

    /// Tells the other replicas that the job still runs.
    pub(super) async fn renew(&self) -> Result<(), NotWritten> {
        self.write(|phase| self.renewed(phase, 0)).await
    }

    /// Counts a part of `bytes` as stored, before it is written, if the quota of the user and
    /// that of the installation admit it (JOB-1.4).
    ///
    /// # Errors
    ///
    /// The code the job ends with.
    pub(super) async fn reserve(&self, bytes: u64) -> Result<(), ErrorCode> {
        self.admit(bytes).await?;
        let is_written = self.persist(|phase| self.renewed(phase, bytes)).await;
        is_written.then_some(()).ok_or(ErrorCode::JobInterrupted)
    }

    /// Whether the job is still of this replica, which its store confirms.
    pub(super) async fn holds(&self) -> bool {
        self.persist(|phase| self.renewed(phase, 0)).await
    }

    async fn admit(&self, bytes: u64) -> Result<(), ErrorCode> {
        let owner = self.state.lock().await.record.owner.clone();
        let records = self.jobs.board.records();
        let fits = |owner, maximum: u64| {
            let stored = board::held(&records, owner).stored_bytes;
            stored.saturating_add(bytes) <= maximum
        };
        if !fits(Some(&owner), self.jobs.settings.max_stored_bytes_per_user) {
            return Err(ErrorCode::JobUserQuota);
        }
        if !fits(None, self.jobs.settings.max_stored_bytes_total) {
            return Err(ErrorCode::JobStorageFull);
        }
        Ok(())
    }

    /// `phase` renewed, with `bytes` more stored.
    fn renewed(&self, phase: &JobPhase, bytes: u64) -> JobPhase {
        let JobPhase::Running(run) = phase else {
            return phase.clone();
        };
        JobPhase::Running(JobRun {
            renewals: run.renewals.saturating_add(1),
            rows: self.rows.load(Ordering::Relaxed),
            stored_bytes: run.stored_bytes.saturating_add(bytes),
            ..*run
        })
    }

    /// Ends the run with `phase`. Whether it was written.
    pub(super) async fn finish(&self, phase: &JobPhase) -> bool {
        self.persist(|_| phase.clone()).await
    }

    /// Writes what `next` gives for the phase now, trying again while the store does not answer
    /// and the job is still of this replica. Whether it was written.
    async fn persist(&self, next: impl Fn(&JobPhase) -> JobPhase) -> bool {
        loop {
            match self.write(&next).await {
                Ok(()) => return true,
                Err(NotWritten::Lost) => return false,
                Err(NotWritten::Unavailable) => {
                    tokio::time::sleep(self.jobs.settings.times.look).await;
                }
            }
        }
    }

    /// Writes what `next` gives for the phase now.
    async fn write(&self, next: impl FnOnce(&JobPhase) -> JobPhase) -> Result<(), NotWritten> {
        let mut state = self.state.lock().await;
        let now = self.jobs.clock.now_monotonic();
        let times = self.jobs.settings.times;
        if now.duration_since(state.written_at) >= times.lost_after {
            return Err(NotWritten::Lost);
        }
        let record = JobRecord {
            phase: next(&state.record.phase),
            ..state.record.clone()
        };
        // Kept before the write, which may be abandoned half done.
        state.unanswered.push(record.clone());
        let writing = self.confirmed(&mut state, &record);
        let written = tokio::time::timeout(times.renew, writing).await;
        let version = written.unwrap_or(Err(NotWritten::Unavailable))?;
        *state = State {
            record,
            version,
            written_at: now,
            unanswered: Vec::new(),
        };
        Ok(())
    }

    /// The version of `record` once written over the state of this replica, also when that is a
    /// write whose answer did not come.
    async fn confirmed(
        &self,
        state: &mut State,
        record: &JobRecord,
    ) -> Result<Version, NotWritten> {
        for _ in 0..2 {
            let written = self.jobs.write(record.clone(), &state.version).await;
            if let Some(version) = written.map_err(|_| NotWritten::Unavailable)? {
                return Ok(version);
            }
            let found = self.jobs.store.find(self.job_id).await;
            let found = found.map_err(|_| NotWritten::Unavailable)?;
            match found {
                Some(found) if state.unanswered.contains(&found.record) => {
                    state.version = found.version;
                    if found.record == *record {
                        return Ok(state.version.clone());
                    }
                }
                _ => return Err(NotWritten::Lost),
            }
        }
        Err(NotWritten::Unavailable)
    }
}
