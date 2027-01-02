//! The requests of a batch (API-5): each waits in the work place until its user has a free
//! simultaneous request, on any replica, and then runs as a query of the lane of its caller, whose
//! client is the store. Who made it collects its result for some minutes.

use std::collections::BTreeSet;
use std::sync::Arc;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::request::Request;
use accipiter_contracts::failure::AccipiterError;
use accipiter_ports::{
    CancelledBy, ConcurrencySlot, FoundJob, Identity, JobPhase, JobPlace, JobRecord, JobWork,
    LimitedUser, PlanLimits, RequestContext, RequestOutcome, RequestOwner,
};
use tokio::task::JoinSet;

use super::super::progress::Progress;
use super::super::question::Question;
use super::super::refusal::Refusal;
use super::super::timings::StageTimings;
use super::super::withdrawal::DroppedRequest;
use super::super::{QueryPath, Received, failures, records};
use super::collection::{Collecting, NOT_READY_RETRY_SECONDS};
use super::creation::{NewJob, Room, store_code};
use super::running::Given;
use super::{Jobs, board};

impl QueryPath {
    /// Takes the `requests` of a batch that `identity` sends with `received`, and gives the
    /// identifier of each, in order (API-5.1). What fails in one of them is of that one alone.
    ///
    /// # Errors
    ///
    /// `ACC_JOB_NOT_ENABLED` without jobs; `ACC_LIM_RATE` when they do not all fit in the requests
    /// per minute (API-5.1a); the code of the room for their results (JOB-1.4), or of the store.
    /// Nothing runs then, and the refusal is recorded.
    pub async fn create_batch(
        self: &Arc<Self>,
        received: &Received,
        identity: &Identity,
        requests: Vec<Request>,
    ) -> Result<Vec<RequestId>, Box<ErrorDocument>> {
        match self.batch_created(received, identity, requests).await {
            Ok(created) => Ok(created),
            Err(refusal) => {
                let context = records::context(received, Some(identity));
                Err(self.refuse_creation(received, refusal, context).await)
            }
        }
    }

    async fn batch_created(
        self: &Arc<Self>,
        received: &Received,
        identity: &Identity,
        requests: Vec<Request>,
    ) -> Result<Vec<RequestId>, Refusal> {
        let request_id = received.request_id;
        let refused = |code| Refusal::from(failures::code(code, request_id));
        let jobs = self.jobs.as_ref();
        let jobs = jobs.ok_or_else(|| refused(ErrorCode::JobNotEnabled))?;
        let user = LimitedUser::of(identity);
        let limits = &self.components.limits;
        let admitted = limits
            .admit_rate(&user)
            .and_then(|()| limits.admit_lists(&user, requests.len().saturating_sub(1)));
        admitted.map_err(|rejection| failures::limit(rejection, request_id))?;
        jobs.make_room(identity, request_id, Room::ForAResult)
            .await?;
        let mut created = Vec::with_capacity(requests.len());
        let mut creating = JoinSet::new();
        for request in requests {
            let one = self.identity.start();
            let one = one.map_err(|_| refused(ErrorCode::Internal))?;
            created.push(one);
            let one = Received {
                request_id: one,
                timings: StageTimings::default(),
                answer_slot: None,
                dropped: DroppedRequest::default(),
                takes_jobs: false,
                ..received.clone()
            };
            let (path, jobs, identity) = (Arc::clone(self), Arc::clone(jobs), identity.clone());
            creating.spawn(async move { path.create_one(&jobs, &identity, request, &one).await });
        }
        let mut failed = None;
        while let Some(one) = creating.join_next().await {
            let one = one.unwrap_or(Err(ErrorCode::Internal));
            failed = failed.or(one.err());
        }
        if let Some(code) = failed {
            for request_id in created {
                // One that stays leaves as a batch that nobody collects.
                let _ = jobs.store.remove(request_id).await;
            }
            return Err(refused(code));
        }
        jobs.work.notify_one();
        Ok(created)
    }

    /// Creates `received`, a request of a batch: waiting for its turn, or refused by its pin.
    async fn create_one(
        &self,
        jobs: &Jobs,
        identity: &Identity,
        request: Request,
        received: &Received,
    ) -> Result<(), ErrorCode> {
        let request = Arc::new(request);
        let mut context = records::context(received, Some(identity));
        let question = Question::Client(Arc::clone(&request));
        let pinned = question
            .pin(&self.components, identity, received, &mut context)
            .await;
        let pin = match pinned {
            Ok(pin) => pin,
            Err(refusal) => {
                let refused = (refusal, context);
                return self.refuse_one(jobs, identity, received, refused).await;
            }
        };
        let new = NewJob {
            received,
            identity,
            request: &request,
            pinned: &pin.facts,
            work: JobWork::Batch,
        };
        let owner = RequestOwner::of(identity);
        Progress::wait_in_queue(&self.components, received.request_id, owner).await;
        let now = jobs.clock.now_utc();
        let record = new.record(JobPhase::Queued { since: now }, now);
        let written = jobs.store.create(&record, Some(&new.request())).await;
        let version = written.map_err(store_code)?;
        jobs.saw(FoundJob { record, version });
        Ok(())
    }

    /// Keeps the error of `received`, a request of a batch, for who collects it.
    async fn refuse_one(
        &self,
        jobs: &Jobs,
        identity: &Identity,
        received: &Received,
        (refusal, context): (Refusal, RequestContext),
    ) -> Result<(), ErrorCode> {
        let request_id = received.request_id;
        let error = self.refuse_creation(received, refusal, context).await;
        let outcome = RequestOutcome::Failed(error.clone());
        Progress::new(&self.components, request_id, identity)
            .end(outcome)
            .await;
        let now = jobs.clock.now_utc();
        let record = JobRecord {
            job_id: request_id,
            work: JobWork::Batch,
            owner: RequestOwner::of(identity),
            created_at: now,
            manifest_id: None,
            runs: 0,
            interruptions: 0,
            phase: JobPhase::Stopped {
                started_at: None,
                finished_at: now,
                cancelled: false,
                error,
            },
        };
        let written = jobs.store.create(&record, None).await;
        written.map(drop).map_err(store_code)
    }

    /// Runs the requests of batches that wait, those whose user has a free simultaneous request
    /// (API-5.1a).
    pub(super) async fn take_waiting(self: &Arc<Self>, jobs: &Arc<Jobs>) {
        let mut busy: BTreeSet<(String, String)> = BTreeSet::new();
        for job_id in board::waiting(&jobs.board.records()) {
            if *jobs.stopping.borrow() {
                return;
            }
            let Ok(Some(found)) = jobs.store.find(job_id).await else {
                continue;
            };
            jobs.saw(found.clone());
            let owner = &found.record.owner;
            let owner = (
                owner.issuer_id.as_str().to_owned(),
                owner.subject.as_str().to_owned(),
            );
            let waits = matches!(found.record.phase, JobPhase::Queued { .. });
            if !waits || busy.contains(&owner) {
                continue;
            }
            let Ok(asked) = jobs.store.request(job_id).await else {
                continue;
            };
            // One that cannot be read runs to its error, which takes nothing.
            let slot = match &asked {
                Some(asked) => {
                    let user = LimitedUser::of(&asked.identity);
                    let Some(slot) = self.components.limits.free_slot(&user) else {
                        busy.insert(owner);
                        continue;
                    };
                    Some(Arc::new(slot))
                }
                None => None,
            };
            let given = Given {
                asked,
                slot,
                ..Given::default()
            };
            self.take_job(jobs, found, (JobPlace::Caller, given)).await;
        }
    }

    /// Waits until the request `requested` of a batch of `identity` ended and the one that
    /// collects it, `received`, has a free simultaneous request: at most the timeout of its lane
    /// (API-5.3).
    ///
    /// # Errors
    ///
    /// The code of a limit, `ACC_REC_REQUEST_NOT_FOUND`, `ACC_JOB_NOT_READY`, or that of the store.
    pub(super) async fn batch_turn(
        &self,
        received: &Received,
        identity: &Identity,
        requested: &str,
    ) -> Result<Arc<ConcurrencySlot>, Box<ErrorDocument>> {
        let reading = received.request_id;
        let user = LimitedUser::of(identity);
        let limits = &self.components.limits;
        let refused = |rejection| Box::new(failures::limit(rejection, reading));
        limits.admit_rate(&user).map_err(refused)?;
        let longest = limits
            .execution_limits(&user, PlanLimits::default())
            .timeout();
        let since = self.components.clock.now_monotonic();
        loop {
            let owned = self.owned(identity, requested, (reading, Collecting::Batch));
            let (jobs, found) = owned.await?;
            let ended = found.record.phase.is_final();
            if ended && let Some(slot) = limits.free_slot(&user) {
                limits.admit_quota(&user).map_err(refused)?;
                let slot = Arc::new(slot);
                if let Some(answer) = &received.answer_slot {
                    answer.keep(Arc::clone(&slot));
                }
                return Ok(slot);
            }
            let waited = if ended {
                jobs.waits(since, longest).await
            } else {
                jobs.waits_for_end(found.record.job_id, (since, longest))
                    .await
            };
            if !waited {
                let error = AccipiterError::new(ErrorCode::JobNotReady, reading);
                let error = error.with_retry_after_seconds(NOT_READY_RETRY_SECONDS);
                return Err(Box::new(failures::document(error, reading)));
            }
        }
    }

    /// Ends the request `request_id` of a batch, cancelled by `by`, if it still waits for its turn;
    /// whether it did.
    pub(in crate::query) async fn cancel_waiting(
        &self,
        request_id: RequestId,
        by: CancelledBy,
    ) -> bool {
        let Some(jobs) = &self.jobs else {
            return false;
        };
        let Ok(Some(found)) = jobs.store.find(request_id).await else {
            return false;
        };
        let waits = matches!(found.record.phase, JobPhase::Queued { .. });
        if !waits || found.record.work != JobWork::Batch {
            return false;
        }
        let document = failures::code(ErrorCode::RecCancelled, request_id);
        self.stop_waiting(jobs, &found, document, Some(by)).await
    }
}
