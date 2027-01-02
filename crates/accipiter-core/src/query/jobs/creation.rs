//! Creating a job: the limits of who asks, what it pins and the room there is, and then the job in
//! the queue (JOB-1.2, JOB-1.4, JOB-2.2b). Its question is compiled when it runs.

use std::sync::Arc;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::job::{Job, JobKind};
use accipiter_contracts::documents::request::Request;
use accipiter_contracts::failure::AccipiterError;
use accipiter_ports::{
    Identity, JobPhase, JobPin, JobRecord, JobRequest, LimitRejection, LimitedUser, RequestContext,
    RequestOwner, StoreError, UtcTimestamp,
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
        let mut context = records::context(received, Some(identity));
        let created = self.created(received, identity, request, &mut context);
        match created.await {
            Ok(job) => Ok(job),
            Err(refusal) => {
                let document = refusal.document.clone();
                let grouped = self.refusal_grouped(received, &document, &context);
                if !grouped.await {
                    self.record_quietly(&refusal.record(received, context))
                        .await;
                }
                Err(document)
            }
        }
    }

    async fn created(
        &self,
        received: &Received,
        identity: &Identity,
        request: &Request,
        context: &mut RequestContext,
    ) -> Result<Job, Refusal> {
        let request_id = received.request_id;
        let refused = |code| Refusal::from(failures::code(code, request_id));
        let jobs = self.jobs.as_ref();
        let jobs = jobs.ok_or_else(|| refused(ErrorCode::JobNotEnabled))?;
        self.limit_creation(received, identity)?;
        let claiming = self.claim_key(received, identity, request).await?;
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

/// What a job is created from.
pub(in crate::query) struct NewJob<'a> {
    pub(in crate::query) received: &'a Received,
    pub(in crate::query) identity: &'a Identity,
    pub(in crate::query) request: &'a Request,
    pub(in crate::query) pinned: &'a PinnedFacts,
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
        let failed = |error: StoreError| Box::new(store_failure(error, new.received));
        let owner = RequestOwner::of(new.identity);
        let _one = self.creating.lock().await;
        let now = self.clock.now_utc();
        self.refresh(Again::Queued).await.map_err(failed)?;
        if let Err(first) = self.admit(&owner, request_id, now) {
            // What this replica knows may be old: others may have removed results since.
            self.refresh(Again::All).await.map_err(failed)?;
            self.admit(&owner, request_id, now).map_err(|_| first)?;
        }
        let record = JobRecord {
            job_id: request_id,
            kind: JobKind::Query,
            owner,
            created_at: now,
            manifest_id: new.pinned.manifest_id.clone(),
            runs: 0,
            interruptions: 0,
            phase: JobPhase::Queued { since: now },
        };
        let written = self.store.create(&record, &request(new)).await;
        let version = written.map_err(failed)?;
        self.saw(accipiter_ports::FoundJob {
            record: record.clone(),
            version,
        });
        self.work.notify_one();
        document::job(&record, self.position(request_id), now, request_id)
    }

    /// Whether there is room for the results of `owner` and in the queue (JOB-1.4, JOB-2.2b).
    fn admit(
        &self,
        owner: &RequestOwner,
        request_id: RequestId,
        now: UtcTimestamp,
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
        let queued = u64::try_from(board::queue(&records).len()).unwrap_or(u64::MAX);
        if queued >= settings.queue_length {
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

/// The document of a job that `error` kept from being written.
fn store_failure(error: StoreError, received: &Received) -> ErrorDocument {
    let code = match error {
        StoreError::Full => ErrorCode::JobStorageFull,
        StoreError::Unavailable => error.code(),
    };
    failures::code(code, received.request_id)
}

/// What is kept of `new`: what its run compiles. Its ticket is no longer needed (SES-7.6), and
/// its key belongs to the request that created it.
fn request(new: &NewJob<'_>) -> JobRequest {
    let pinned = new.pinned;
    JobRequest {
        identity: new.identity.clone(),
        door: new.received.door,
        request: Request {
            session: None,
            idempotency_key: None,
            allow_background: None,
            ..new.request.clone()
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
