//! Creating a job: the limits of who asks, what it pins and the room there is, and then the job in
//! the queue (JOB-1.2, JOB-1.4, JOB-2.2b). Its question is compiled when it runs.

use std::sync::Arc;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::job::Job;
use accipiter_contracts::documents::request::Request;
use accipiter_contracts::failure::AccipiterError;
use accipiter_ports::{
    ExportFormat, Identity, JobPhase, JobPin, JobRecord, JobRequest, JobWork, LimitRejection,
    LimitedUser, RequestContext, RequestOwner, StoreError, UtcTimestamp,
};

use super::super::idempotency::{Claiming, Hold};
use super::super::question::Question;
use super::super::records::{self, PinnedFacts};
use super::super::refusal::Refusal;
use super::super::timings::Stage;
use super::super::{QueryPath, Received, failures};
use super::board::{self, Again};
use super::{Jobs, document};

/// The longest `retry_after_seconds` of a full queue (LIM-5.2).
const QUEUE_RETRY_SECONDS: u64 = 60;

/// The `retry_after_seconds` of a user whose quota only jobs that run take.
const QUOTA_RETRY_SECONDS: u64 = 60;

impl QueryPath {
    /// Creates the job of `request`, that `identity` asks with `received`, whose identifier it
    /// takes (JOB-1.2a), or gives the one that the same key created before (JOB-2.8).
    ///
    /// # Errors
    ///
    /// `ACC_JOB_NOT_ENABLED` without jobs (JOB-1.6); the error of a limit, of the pin, of the room
    /// for results or of the queue; or that of the store. Each is recorded (JOB-1.2a).
    pub async fn create_job(
        &self,
        received: &Received,
        identity: &Identity,
        request: &Request,
    ) -> Result<Job, Box<ErrorDocument>> {
        let asked = (request, JobWork::Query);
        self.create_work(received, identity, asked).await
    }

    /// As [`QueryPath::create_job`], the job that exports the result of `request` to a file of
    /// `format` (JOB-5.1).
    ///
    /// # Errors
    ///
    /// As [`QueryPath::create_job`].
    pub async fn create_export(
        &self,
        received: &Received,
        identity: &Identity,
        request: &Request,
        format: ExportFormat,
    ) -> Result<Job, Box<ErrorDocument>> {
        let asked = (request, JobWork::Export(format));
        self.create_work(received, identity, asked).await
    }

    async fn create_work(
        &self,
        received: &Received,
        identity: &Identity,
        asked: (&Request, JobWork),
    ) -> Result<Job, Box<ErrorDocument>> {
        let mut context = records::context(received, Some(identity));
        let created = self.created(received, identity, asked, &mut context);
        match created.await {
            Ok(job) => Ok(job),
            Err(refusal) => Err(self.refuse_creation(received, refusal, context).await),
        }
    }

    /// Records that `received` created nothing because of `refusal`, and gives its document.
    pub(super) async fn refuse_creation(
        &self,
        received: &Received,
        refusal: Refusal,
        context: RequestContext,
    ) -> Box<ErrorDocument> {
        let document = refusal.document.clone();
        let grouped = self.refusal_grouped(received, &document, &context);
        if !grouped.await {
            self.record_quietly(&refusal.record(received, context))
                .await;
        }
        document
    }

    async fn created(
        &self,
        received: &Received,
        identity: &Identity,
        (request, work): (&Request, JobWork),
        context: &mut RequestContext,
    ) -> Result<Job, Refusal> {
        let request_id = received.request_id;
        let refused = |code| Refusal::from(failures::code(code, request_id));
        let jobs = self.jobs.as_ref();
        let jobs = jobs.ok_or_else(|| refused(ErrorCode::JobNotEnabled))?;
        self.limit_creation(received, identity)?;
        let claiming = self.claim_key(received, identity, (request, work)).await?;
        let hold = match claiming {
            Claiming::Job(job) => return Ok(*job),
            // What another query of this content computes is no job: this one begins its own.
            Claiming::Alone | Claiming::Joined(_) => Hold::default(),
            Claiming::First(hold) => hold,
        };
        let question = Question::Client(Arc::new(request.clone()));
        let stage = self.time(received, Stage::Pin);
        let pinned = question
            .pin(&self.components, identity, received, context)
            .await?;
        drop(stage);
        let job = NewJob {
            received,
            identity,
            request,
            pinned: &pinned.facts,
            work,
        };
        let job = jobs.create(&job).await?;
        hold.became(&job).await;
        Ok(job)
    }

    /// The limits of a creation: the requests per minute of the lane of its caller and its daily
    /// quota, never the simultaneous requests (JOB-2.2b, LIM-4.4).
    fn limit_creation(&self, received: &Received, identity: &Identity) -> Result<(), Refusal> {
        let user = LimitedUser::of(identity);
        let limits = &self.components.limits;
        let _stage = self.time(received, Stage::Limit);
        let admitted = limits
            .admit_rate(&user)
            .and_then(|()| limits.admit_quota(&user));
        admitted.map_err(|rejection| failures::limit(rejection, received.request_id).into())
    }
}

/// What has to have room for something new.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Room {
    /// The results of its user and of all, and the queue.
    ForAJob,
    /// The results alone: it does not wait in the queue.
    ForAResult,
}

/// What a job is created from.
pub(in crate::query) struct NewJob<'a> {
    pub(in crate::query) received: &'a Received,
    pub(in crate::query) identity: &'a Identity,
    pub(in crate::query) request: &'a Request,
    pub(in crate::query) pinned: &'a PinnedFacts,
    pub(in crate::query) work: JobWork,
}

impl NewJob<'_> {
    /// The state of the new job in `phase`, created at `now`.
    pub(super) fn record(&self, phase: JobPhase, now: UtcTimestamp) -> JobRecord {
        JobRecord {
            job_id: self.received.request_id,
            work: self.work,
            owner: RequestOwner::of(self.identity),
            created_at: now,
            manifest_id: Some(self.pinned.manifest_id.clone()),
            runs: 0,
            interruptions: 0,
            phase,
        }
    }

    /// What is kept of it: what its run compiles. Its ticket is no longer needed (SES-7.6), and
    /// its key belongs to the request that created it.
    pub(super) fn request(&self) -> JobRequest {
        let pinned = self.pinned;
        JobRequest {
            identity: self.identity.clone(),
            door: self.received.door,
            request: Request {
                session: None,
                idempotency_key: None,
                allow_background: None,
                ..self.request.clone()
            },
            pin: JobPin {
                session_id: pinned.session_id.clone(),
                past_session: pinned.past_session,
                model: pinned.model.clone(),
                manifest_id: pinned.manifest_id.clone(),
                reference_time: pinned.reference_time.clone(),
                time_zone: pinned.time_zone.clone(),
            },
        }
    }
}

impl Jobs {
    /// Puts `new` in the queue, if there is room for it and for its result.
    ///
    /// # Errors
    ///
    /// The code of JOB-1.4 or JOB-2.2b, or of the store.
    pub(in crate::query) async fn create(
        &self,
        new: &NewJob<'_>,
    ) -> Result<Job, Box<ErrorDocument>> {
        let request_id = new.received.request_id;
        let failed = |error: StoreError| Box::new(failures::code(store_code(error), request_id));
        let _one = self.creating.lock().await;
        self.make_room(new.identity, request_id, Room::ForAJob)
            .await?;
        let now = self.clock.now_utc();
        let record = new.record(JobPhase::Queued { since: now }, now);
        let written = self.store.create(&record, Some(&new.request())).await;
        let version = written.map_err(failed)?;
        self.saw(accipiter_ports::FoundJob {
            record: record.clone(),
            version,
        });
        self.work.notify_one();
        document::job(&record, self.position(request_id), now, request_id)
    }

    /// Checks that there is `room` for what `identity` creates with `request_id`, as the store says
    /// now (JOB-1.4, JOB-2.2b).
    ///
    /// # Errors
    ///
    /// The code of what is full, or of the store.
    pub(super) async fn make_room(
        &self,
        identity: &Identity,
        request_id: RequestId,
        room: Room,
    ) -> Result<(), Box<ErrorDocument>> {
        let failed = |error| Box::new(failures::code(store_code(error), request_id));
        let owner = RequestOwner::of(identity);
        let now = self.clock.now_utc();
        self.refresh(Again::Queued).await.map_err(failed)?;
        if let Err(first) = self.admit(&owner, request_id, (room, now)) {
            // What this replica knows may be old: others may have removed results since.
            self.refresh(Again::All).await.map_err(failed)?;
            let admitted = self.admit(&owner, request_id, (room, now));
            admitted.map_err(|_| first)?;
        }
        Ok(())
    }

    fn admit(
        &self,
        owner: &RequestOwner,
        request_id: RequestId,
        (room, now): (Room, UtcTimestamp),
    ) -> Result<(), Box<ErrorDocument>> {
        let settings = &self.settings;
        let records = self.board.records();
        let stored = |owner| board::held(&records, owner).stored_bytes;
        if stored(Some(owner)) >= settings.max_stored_bytes_per_user {
            let error = AccipiterError::new(ErrorCode::JobUserQuota, request_id)
                .with_retry_after_seconds(first_expiry(&records, owner, now));
            return Err(Box::new(failures::document(error, request_id)));
        }
        if stored(None) >= settings.max_stored_bytes_total {
            return Err(Box::new(failures::code(
                ErrorCode::JobStorageFull,
                request_id,
            )));
        }
        if room == Room::ForAJob && !self.has_queue_room() {
            let rejection = LimitRejection::QueueFull {
                retry_after_seconds: self.queue_retry_seconds(),
            };
            return Err(Box::new(failures::limit(rejection, request_id)));
        }
        Ok(())
    }

    /// The `retry_after_seconds` of the queue of the lane (LIM-5.2).
    pub(super) fn queue_retry_seconds(&self) -> u64 {
        self.settings
            .queue_wait
            .as_secs()
            .clamp(1, QUEUE_RETRY_SECONDS)
    }

    /// The approximate position of `job_id` in the queue, from 1.
    pub(super) fn position(&self, job_id: RequestId) -> Option<u64> {
        let queue = board::queue(&self.board.records());
        let before = queue.iter().position(|queued| *queued == job_id)?;
        u64::try_from(before.saturating_add(1)).ok()
    }
}

/// The seconds until the first stored result of `owner` expires.
fn first_expiry(records: &[JobRecord], owner: &RequestOwner, now: UtcTimestamp) -> u64 {
    let stored = records.iter().filter(|record| record.owner == *owner);
    let expiry = stored.filter_map(|record| match &record.phase {
        JobPhase::Succeeded { result, .. } => Some(result.expires_at.unix_nanoseconds()),
        _ => None,
    });
    let seconds = |expiry: i128| {
        let left = expiry.saturating_sub(now.unix_nanoseconds());
        u64::try_from(left / 1_000_000_000).unwrap_or(0).max(1)
    };
    expiry.min().map_or(QUOTA_RETRY_SECONDS, seconds)
}

/// The code of `error`, which kept something from being created.
pub(super) const fn store_code(error: StoreError) -> ErrorCode {
    match error {
        StoreError::Full => ErrorCode::JobStorageFull,
        StoreError::Unavailable => error.code(),
    }
}
