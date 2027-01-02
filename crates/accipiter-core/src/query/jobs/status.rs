//! The jobs of a user: one, which a client may wait for, all, and the end of one (JOB-2.4 to
//! JOB-2.7). None delivers data.

use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::Duration;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::capabilities::JobLimits;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::job::Job;
use accipiter_ports::{
    CancelledBy, FoundJob, Identity, JobPhase, JobRecord, JobWork, LimitedUser, MonotonicInstant,
    RequestOwner, Scope, StoreError, UtcTimestamp,
};
use serde_json::Map;

use super::super::{QueryPath, Received, failures};
use super::board::{self, Again};
use super::upkeep::EXPIRED_KEPT;
use super::{ATTEMPTS, Jobs, after, document};

/// The most jobs of a list (JOB-2.6).
const LISTED: usize = 1_000;

/// The answer to the cancellation of a job (JOB-2.7).
#[derive(Debug, Clone, PartialEq)]
pub enum JobCancellation {
    /// It ends in a moment, or ended now.
    Requested(Job),
    /// It had ended: it is unchanged.
    AlreadyEnded(Job),
}

impl QueryPath {
    /// How long a status request that asks to wait `asked` waits at most (JOB-2.5).
    #[must_use]
    pub fn job_wait(&self, asked: Duration) -> Duration {
        let jobs = self.jobs.as_ref();
        jobs.map_or(asked, |jobs| asked.min(jobs.settings.status_wait_max))
    }

    /// The job `requested`, an identifier as the client wrote it, when `identity` created it. With
    /// `wait`, the answer comes once its state is another one, or after that time (JOB-2.5).
    ///
    /// # Errors
    ///
    /// `ACC_JOB_NOT_FOUND` for a job of another user, for one that does not exist and without jobs
    /// (JOB-1.5, JOB-1.6); the error of the store; and, for who waits, that of the simultaneous
    /// requests of the user.
    pub async fn job_status(
        &self,
        received: &Received,
        identity: &Identity,
        requested: &str,
        wait: Option<Duration>,
    ) -> Result<Job, Box<ErrorDocument>> {
        self.status_of(received, identity, (requested, wait), is_job)
            .await
    }

    /// As [`QueryPath::job_status`], of an export.
    ///
    /// # Errors
    ///
    /// As [`QueryPath::job_status`], and `ACC_JOB_NOT_FOUND` for a job of another kind.
    pub async fn export_status(
        &self,
        received: &Received,
        identity: &Identity,
        requested: &str,
        wait: Option<Duration>,
    ) -> Result<Job, Box<ErrorDocument>> {
        let is_export = |work| matches!(work, JobWork::Export(_));
        self.status_of(received, identity, (requested, wait), is_export)
            .await
    }

    async fn status_of(
        &self,
        received: &Received,
        identity: &Identity,
        (requested, wait): (&str, Option<Duration>),
        is_one: fn(JobWork) -> bool,
    ) -> Result<Job, Box<ErrorDocument>> {
        let reading = received.request_id;
        let unknown = (reading, ErrorCode::JobNotFound);
        let (jobs, found) = self.find_own(identity, requested, unknown, is_one).await?;
        let first = found.record.phase.state();
        let Some(wait) = wait.filter(|_| !found.record.phase.is_final()) else {
            return jobs.document(&found.record, reading);
        };
        let user = LimitedUser::of(identity);
        let _slot = self
            .components
            .limits
            .admit_concurrent(&user)
            .map_err(|rejection| Box::new(failures::limit(rejection, reading)))?;
        let wait = self.job_wait(wait);
        let since = jobs.clock.now_monotonic();
        let mut last = found;
        while last.record.phase.state() == first && jobs.waits(since, wait).await {
            (_, last) = self.own_job(identity, requested, reading).await?;
        }
        jobs.document(&last.record, reading)
    }

    /// The jobs of `identity` that did not expire long ago, the newest first (JOB-2.6).
    ///
    /// # Errors
    ///
    /// The error of the store.
    pub async fn list_jobs(
        &self,
        received: &Received,
        identity: &Identity,
    ) -> Result<Vec<Job>, Box<ErrorDocument>> {
        let reading = received.request_id;
        let Some(jobs) = &self.jobs else {
            return Ok(Vec::new());
        };
        let owner = RequestOwner::of(identity);
        let read = jobs.refresh(Again::Of(&owner)).await;
        read.map_err(|error| unavailable(error, reading))?;
        let now = jobs.clock.now_utc();
        let mut own: Vec<JobRecord> = jobs.board.records();
        own.retain(|record| {
            record.owner == owner && is_job(record.work) && jobs.is_listed(record, now)
        });
        own.sort_by_key(|record| std::cmp::Reverse((record.created_at, record.job_id)));
        own.truncate(LISTED);
        own.iter()
            .map(|record| jobs.document(record, reading))
            .collect()
    }

    /// The limits of the jobs of `identity` and what it uses of them (DIS-7.1, JOB-1.4); `None`
    /// without the scope of the jobs, and where there are none (JOB-1.6).
    ///
    /// # Errors
    ///
    /// The error of the store.
    pub(in crate::query) async fn job_limits(
        &self,
        identity: &Identity,
    ) -> Result<Option<JobLimits>, StoreError> {
        let Some(jobs) = &self.jobs else {
            return Ok(None);
        };
        if !identity.scopes.contains(&Scope::Background) {
            return Ok(None);
        }
        let owner = RequestOwner::of(identity);
        jobs.refresh(Again::Of(&owner)).await?;
        let held = board::held(&jobs.board.records(), Some(&owner));
        let settings = &jobs.settings;
        let limit = |value| NonZeroU64::new(value).unwrap_or(NonZeroU64::MIN);
        Ok(Some(JobLimits {
            max_concurrent: limit(settings.max_concurrent_per_user),
            running: held.running,
            max_stored_bytes: limit(settings.max_stored_bytes_per_user),
            stored_bytes: held.stored_bytes,
            result_ttl_seconds: limit(settings.result_ttl.as_secs()),
            max_stored_bytes_total: limit(settings.max_stored_bytes_total),
            additional: Map::new(),
        }))
    }

    /// Cancels the job `requested` of `identity` (JOB-2.7): one that waits ends now, and one that
    /// runs at the next look of its replica at its cancellation mark (LIM-8).
    ///
    /// # Errors
    ///
    /// As [`QueryPath::job_status`].
    pub async fn cancel_job(
        &self,
        received: &Received,
        identity: &Identity,
        requested: &str,
    ) -> Result<JobCancellation, Box<ErrorDocument>> {
        let reading = received.request_id;
        let by = CancelledBy::Client;
        for _ in 0..ATTEMPTS {
            let (jobs, found) = self.own_job(identity, requested, reading).await?;
            let job_id = found.record.job_id;
            if found.record.phase.is_final() {
                let job = jobs.document(&found.record, reading)?;
                return Ok(JobCancellation::AlreadyEnded(job));
            }
            if matches!(found.record.phase, JobPhase::Running(_)) {
                let marked = self.components.statuses.mark_cancelled(job_id, by).await;
                marked.map_err(|error| unavailable(error, reading))?;
                let job = jobs.document(&found.record, reading)?;
                return Ok(JobCancellation::Requested(job));
            }
            let document = failures::code(ErrorCode::RecCancelled, job_id);
            if self.stop_waiting(jobs, &found, document, Some(by)).await {
                let (jobs, ended) = self.own_job(identity, requested, reading).await?;
                let job = jobs.document(&ended.record, reading)?;
                return Ok(JobCancellation::Requested(job));
            }
        }
        Err(unavailable(StoreError::Unavailable, reading))
    }

    /// The job `requested` when `identity` created it and it is still listed.
    pub(super) async fn own_job(
        &self,
        identity: &Identity,
        requested: &str,
        reading: RequestId,
    ) -> Result<(&Arc<Jobs>, FoundJob), Box<ErrorDocument>> {
        let unknown = (reading, ErrorCode::JobNotFound);
        self.find_own(identity, requested, unknown, is_job).await
    }

    /// The job `requested` when `identity` created it, it is still listed and `is_one` takes its
    /// work; otherwise the code `unknown`, answering the request with it.
    pub(super) async fn find_own(
        &self,
        identity: &Identity,
        requested: &str,
        (reading, unknown): (RequestId, ErrorCode),
        is_one: impl Fn(JobWork) -> bool,
    ) -> Result<(&Arc<Jobs>, FoundJob), Box<ErrorDocument>> {
        let not_found = || Box::new(failures::code(unknown, reading));
        let jobs = self.jobs.as_ref().ok_or_else(not_found)?;
        let job_id = RequestId::parse(requested).map_err(|_| not_found())?;
        let found = jobs.store.find(job_id).await;
        let mut found = found
            .map_err(|error| unavailable(error, reading))?
            .ok_or_else(not_found)?;
        let now = jobs.clock.now_utc();
        let is_own = found.record.owner == RequestOwner::of(identity);
        if !is_own || !is_one(found.record.work) || !jobs.is_listed(&found.record, now) {
            return Err(not_found());
        }
        jobs.saw(found.clone());
        found.record = as_of(found.record, now);
        Ok((jobs, found))
    }
}

impl Jobs {
    /// Waits for the next look at a job since `since`, at most until `longest` after it; whether
    /// there is one.
    pub(super) async fn waits(&self, since: MonotonicInstant, longest: Duration) -> bool {
        let passed = self.clock.now_monotonic().duration_since(since);
        let left = longest.saturating_sub(passed);
        if left.is_zero() {
            return false;
        }
        let mut changed = self.changed.subscribe();
        tokio::select! {
            _ = changed.changed() => {}
            () = tokio::time::sleep(left.min(self.settings.times.look)) => {}
        }
        true
    }

    /// As [`Jobs::waits`], for one who only awaits the end of the job `job_id`: what this replica
    /// writes of another wakes nobody.
    pub(super) async fn waits_for_end(
        &self,
        job_id: RequestId,
        (since, longest): (MonotonicInstant, Duration),
    ) -> bool {
        let passed = self.clock.now_monotonic().duration_since(since);
        let left = longest.saturating_sub(passed);
        if left.is_zero() {
            return false;
        }
        let mut changed = self.changed.subscribe();
        let ended = changed.wait_for(|_| self.board.is_final(job_id));
        let _ = tokio::time::timeout(left.min(self.settings.times.look), ended).await;
        true
    }

    /// What a client reads of `record`, answering `reading`.
    pub(in crate::query) fn document(
        &self,
        record: &JobRecord,
        reading: RequestId,
    ) -> Result<Job, Box<ErrorDocument>> {
        let now = self.clock.now_utc();
        let record = as_of(record.clone(), now);
        document::job(&record, self.position(record.job_id), now, reading)
    }

    /// Whether the job of `record` is still shown at `now` (JOB-2.6).
    fn is_listed(&self, record: &JobRecord, now: UtcTimestamp) -> bool {
        let is_of_a_batch = record.work == JobWork::Batch;
        let stopped_ttl = self.settings.stopped_ttl(record.work);
        match &as_of(record.clone(), now).phase {
            JobPhase::Stopped { finished_at, .. } => after(*finished_at, stopped_ttl) > now,
            // The result of a batch that expired is discarded (API-5.4). One removed before is
            // still told why.
            JobPhase::Expired {
                expired_at, code, ..
            } if is_of_a_batch => {
                *code != ErrorCode::JobExpired && after(*expired_at, stopped_ttl) > now
            }
            JobPhase::Expired { expired_at, .. } => after(*expired_at, EXPIRED_KEPT) > now,
            _ => true,
        }
    }
}

/// Whether `work` is that of a job as its user sees it: a request of a batch is none.
fn is_job(work: JobWork) -> bool {
    work != JobWork::Batch
}

/// `record` at `now`: a result past its time is expired, though no pass removed it yet (OPS-2.5).
pub(super) fn as_of(record: JobRecord, now: UtcTimestamp) -> JobRecord {
    let phase = match record.phase {
        JobPhase::Succeeded {
            started_at,
            finished_at,
            result,
            read_until,
        } if result.expires_at <= now => JobPhase::Expired {
            started_at,
            finished_at,
            expired_at: result.expires_at,
            read_until,
            code: ErrorCode::JobExpired,
        },
        phase => phase,
    };
    JobRecord { phase, ..record }
}

/// The document of a store that failed with `error`.
pub(super) fn unavailable(error: StoreError, reading: RequestId) -> Box<ErrorDocument> {
    Box::new(failures::code(error.code(), reading))
}
