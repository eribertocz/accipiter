//! Requests that are sent again with the same key (REC-10). On the replica that runs the first,
//! the others share its execution; on another they wait for its end; and every replica gives the
//! job that it created.

mod hold;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use accipiter_contracts::canonical::canonical_json;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::ResultFormat;
use accipiter_contracts::documents::job::Job;
use accipiter_contracts::documents::request::Request;
use accipiter_contracts::{NonEmptyText, RequestId};
use accipiter_ports::{
    Claimed, ExportFormat, IdempotencyKeys, Identity, JobPhase, JobWork, KeptKey, KeyClaim,
    KeyOwner, KeyStage, LimitedUser, PlanLimits, RequestOwner,
};
use serde_json::json;
use tokio::sync::watch;

use super::pinning::Pin;
use super::refusal::Refusal;
use super::{QueryPath, Received, failures};
pub(super) use hold::{Hold, Phase};

/// How often a request looks whether the first one, on another replica, ended.
const LOOK: Duration = Duration::from_secs(1);

/// The keys of an installation, and the requests of this replica that hold one.
pub(super) struct Idempotency {
    keys: Arc<dyn IdempotencyKeys>,
    here: Mutex<HashMap<(String, String, String), Arc<Entry>>>,
}

/// A request of this replica that holds a key.
pub(super) struct Entry {
    content: String,
    shared_as: String,
    phase: watch::Sender<Phase>,
}

/// What a request with a key does.
pub(super) enum Claiming {
    /// It has no key: it goes on by itself.
    Alone,
    /// It is the first with its key.
    First(Hold),
    /// It shares the execution of the first, which pinned this, on this replica.
    Joined(Box<Joined>),
    /// The first became this job.
    Job(Box<Job>),
}

/// The first request with a key, as one that came after sees it.
#[derive(Clone)]
pub(super) struct Joined {
    /// What the first pinned.
    pub(super) pin: Pin,
    /// The first.
    pub(super) entry: Arc<Entry>,
}

impl Entry {
    /// What the execution of the requests with the key is found by.
    pub(super) fn shared_as(&self) -> &str {
        &self.shared_as
    }

    /// Tells those that came after over what the first runs.
    pub(super) fn pinned(&self, pin: Pin) {
        self.phase.send_replace(Phase::Pinned(Box::new(pin)));
    }
}

impl Joined {
    /// The job that the first became, once it ended or became one.
    pub(super) async fn job(&self) -> Option<Box<Job>> {
        let mut phase = self.entry.phase.subscribe();
        let ended = phase.wait_for(|phase| matches!(phase, Phase::Ended | Phase::Job(_)));
        match ended.await.as_deref() {
            Ok(Phase::Job(job)) => Some(job.clone()),
            _ => None,
        }
    }
}

/// How an attempt to take a key went.
enum Attempted {
    Decided(Claiming),
    /// The one that held it ended: it is tried again.
    Again,
}

impl QueryPath {
    /// The same path, which keeps the idempotency keys of its requests in `keys` (REC-10). A path
    /// without them runs every request as a new one.
    #[must_use]
    pub fn with_idempotency(mut self, keys: Arc<dyn IdempotencyKeys>) -> Self {
        self.idempotency = Some(Arc::new(Idempotency {
            keys,
            here: Mutex::default(),
        }));
        self
    }

    /// What `received`, whose result is for `work`, does with the key of `request`, if it has one. It waits for a request of
    /// another replica with the same key at most the timeout of the lane of `identity`.
    ///
    /// # Errors
    ///
    /// `ACC_REC_IDEMPOTENCY_CONFLICT` for a key used with another content (REC-10.4), and
    /// `ACC_OPS_STORAGE_UNAVAILABLE` when the store of the keys does not answer (REC-10.3b).
    pub(super) async fn claim_key(
        &self,
        received: &Received,
        identity: &Identity,
        (request, work): (&Request, JobWork),
    ) -> Result<Claiming, Refusal> {
        let (Some(idempotency), Some(key)) = (&self.idempotency, &request.idempotency_key) else {
            return Ok(Claiming::Alone);
        };
        let request_id = received.request_id;
        let content = self.content(request, work);
        let claim = Claim {
            path: self,
            idempotency,
            key: KeyOwner {
                owner: RequestOwner::of(identity),
                key: key.clone(),
            },
            content: content
                .ok_or_else(|| Refusal::from(failures::code(ErrorCode::Internal, request_id)))?,
            request_id,
        };
        let limits = &self.components.limits;
        let timeout = limits
            .execution_limits(&LimitedUser::of(identity), PlanLimits::default())
            .timeout();
        loop {
            if let Attempted::Decided(claiming) = claim.attempt(timeout).await? {
                return Ok(claiming);
            }
        }
    }

    /// The canonical form of `request`, with its default values and without its key (REC-10.5), and
    /// of what the body of an export or of a set of pages says besides it.
    fn content(&self, request: &Request, work: JobWork) -> Option<String> {
        let mut request = request.clone();
        request.idempotency_key = None;
        request.result_format.get_or_insert(ResultFormat::Arrow);
        request.allow_background.get_or_insert(false);
        if request.session.is_none() && request.time_zone.is_none() {
            let zone = self.components.business_time_zone.clone();
            request.time_zone = NonEmptyText::try_from(zone).ok();
        }
        let request = serde_json::to_value(request).ok()?;
        let content = match work {
            JobWork::Query | JobWork::Batch => request,
            JobWork::Export(ExportFormat::Parquet) => {
                json!({ "request": request, "format": "parquet" })
            }
            JobWork::Export(ExportFormat::Arrow) => {
                json!({ "request": request, "format": "arrow" })
            }
            JobWork::Pages(rows) => json!({ "request": request, "page_rows": rows }),
        };
        canonical_json(&content).ok()
    }
}

/// A request that wants a key.
struct Claim<'a> {
    path: &'a QueryPath,
    idempotency: &'a Arc<Idempotency>,
    key: KeyOwner,
    content: String,
    request_id: RequestId,
}

impl Claim<'_> {
    /// Takes the key, or learns who has it.
    async fn attempt(&self, timeout: Duration) -> Result<Attempted, Refusal> {
        let hold = match self
            .idempotency
            .enter(&self.key, &self.content, self.request_id)
        {
            Ok(hold) => hold,
            Err(entry) => return self.join(&entry).await,
        };
        let taken = self.idempotency.keys.claim(&self.claim()).await;
        let kept = match taken.map_err(|error| self.refused(error.code()))? {
            Claimed::First => return Ok(Attempted::Decided(Claiming::First(hold.taken()))),
            Claimed::Conflict => return Err(self.refused(ErrorCode::RecIdempotencyConflict)),
            Claimed::Held(kept) => kept,
        };
        let claiming = match kept.stage {
            KeyStage::Job => self.job(kept, hold).await?,
            KeyStage::Ended => self.take_over(kept, hold).await?,
            KeyStage::InProgress => self.wait(kept, hold, timeout).await?,
        };
        Ok(claiming)
    }

    /// Joins the request of this replica that holds the key (REC-10.3a).
    async fn join(&self, entry: &Arc<Entry>) -> Result<Attempted, Refusal> {
        if entry.content != self.content {
            return Err(self.refused(ErrorCode::RecIdempotencyConflict));
        }
        let mut phase = entry.phase.subscribe();
        let settled = phase.wait_for(|phase| !matches!(phase, Phase::Preparing));
        let settled = settled.await.map(|phase| phase.clone());
        Ok(match settled {
            Ok(Phase::Pinned(pin)) => Attempted::Decided(Claiming::Joined(Box::new(Joined {
                pin: *pin,
                entry: Arc::clone(entry),
            }))),
            Ok(Phase::Job(job)) => Attempted::Decided(Claiming::Job(job)),
            _ => Attempted::Again,
        })
    }

    /// The job that holds the key; one that failed, was cancelled or is no longer there frees it.
    async fn job(&self, kept: KeptKey, hold: Hold) -> Result<Attempted, Refusal> {
        if let Some(jobs) = &self.path.jobs {
            let owned = jobs.created_before(kept.request_id, self.request_id).await;
            if let Some(job) = owned.map_err(|error| self.refused(error.code()))? {
                return Ok(Attempted::Decided(Claiming::Job(Box::new(job))));
            }
        }
        self.take_over(kept, hold).await
    }

    /// Waits until the request of another replica ends, and then goes on as a new one.
    async fn wait(
        &self,
        kept: KeptKey,
        hold: Hold,
        timeout: Duration,
    ) -> Result<Attempted, Refusal> {
        let clock = &self.path.components.clock;
        let since = clock.now_monotonic();
        loop {
            tokio::time::sleep(LOOK.min(timeout)).await;
            let taken = self.idempotency.keys.claim(&self.claim()).await;
            match taken.map_err(|error| self.refused(error.code()))? {
                Claimed::First => return Ok(Attempted::Decided(Claiming::First(hold.taken()))),
                Claimed::Conflict => return Err(self.refused(ErrorCode::RecIdempotencyConflict)),
                Claimed::Held(now) if now == kept => {
                    if clock.now_monotonic().duration_since(since) >= timeout {
                        return self.take_over(kept, hold).await;
                    }
                }
                // It ended, or another that waited goes on: this one sees which.
                Claimed::Held(_) => return Ok(Attempted::Again),
            }
        }
    }

    /// Goes on as a new request, in place of the one that had the key.
    async fn take_over(&self, kept: KeptKey, hold: Hold) -> Result<Attempted, Refusal> {
        let keys = &self.idempotency.keys;
        let taken = keys.take_over(&self.claim(), kept.request_id).await;
        if taken.map_err(|error| self.refused(error.code()))? {
            return Ok(Attempted::Decided(Claiming::First(hold.taken())));
        }
        Ok(Attempted::Again)
    }

    fn claim(&self) -> KeyClaim<'_> {
        KeyClaim {
            key: &self.key,
            content: &self.content,
            request_id: self.request_id,
            now: self.path.components.clock.now_utc(),
        }
    }

    fn refused(&self, code: ErrorCode) -> Refusal {
        failures::code(code, self.request_id).into()
    }
}

impl super::jobs::Jobs {
    /// The job `job_id`, which a request created with a key, answering `reading`; `None` when it
    /// failed, was cancelled or is no longer there.
    async fn created_before(
        &self,
        job_id: RequestId,
        reading: RequestId,
    ) -> Result<Option<Job>, accipiter_ports::StoreError> {
        let found = self.store.find(job_id).await?;
        let found = found.filter(|found| !matches!(found.record.phase, JobPhase::Stopped { .. }));
        Ok(found.and_then(|found| self.document(&found.record, reading).ok()))
    }
}

impl Idempotency {
    fn here(&self) -> MutexGuard<'_, HashMap<(String, String, String), Arc<Entry>>> {
        self.here.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
