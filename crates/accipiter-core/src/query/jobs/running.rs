//! Running a job: its request goes through the stages of a query in the lane `background`, with
//! the identity of who created it and what it pinned (JOB-1.1, JOB-1.2), and the work place takes
//! its batches as a client would. Its receipt is issued once every part is stored.

use std::sync::{Arc, OnceLock};

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::{ErrorCode, ExecutionCode};
use accipiter_contracts::common::ResultFormat;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{
    ConcurrencySlot, FoundJob, Identity, JobPhase, JobPlace, JobRecord, JobRequest, JobWork,
    LimitedUser, ResultColumn, ResultFingerprinter, StoredResult,
};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use super::super::admission::Admission;
use super::super::idempotency::Hold;
use super::super::outlet::Completed;
use super::super::pinning::Pin;
use super::super::progress::Progress;
use super::super::question::{Keeping, Question};
use super::super::stream::ResultStream;
use super::super::{QueryPath, Received, failures};
use super::claim::Claim;
use super::renewing::Renewing;
use super::taking::FirstPage;
use super::{Jobs, background, collection};

/// How a run ended.
enum Ended {
    /// Its whole result is stored, and this is the first page for the client that waits for it.
    Stored(Box<StoredResult>, Option<FirstPage>),
    /// It failed, or was cancelled.
    Stopped(Box<ErrorDocument>),
}

/// What a run has from who begins it.
#[derive(Default)]
pub(super) struct Given {
    /// What the job asks, if it was read.
    pub(super) asked: Option<JobRequest>,
    /// What it pinned, if it was read.
    pub(super) pin: Option<Pin>,
    /// The request that began it, for the run that answers it.
    pub(super) received: Option<Received>,
    /// The simultaneous request of its user that it takes, in the lane of its caller (LIM-4.3).
    pub(super) slot: Option<Arc<ConcurrencySlot>>,
    /// It ends when the client that waits for it goes away.
    pub(super) left: Option<oneshot::Receiver<()>>,
}

/// What a run left.
pub(super) struct Left {
    /// The job after the run; `None` when another replica has it.
    pub(super) record: Option<JobRecord>,
    /// The first page of a set, for the client that waits for it.
    pub(super) first_page: Option<FirstPage>,
}

impl QueryPath {
    /// Takes the queued job `found`, unless another replica does it first, and runs it in `place`
    /// in a task of its own (JOB-2.2a). Whether this replica took it.
    pub(super) async fn take_job(
        self: &Arc<Self>,
        jobs: &Arc<Jobs>,
        found: FoundJob,
        (place, given): (JobPlace, Given),
    ) -> bool {
        let Ok(Some(claim)) = Claim::take(jobs, found, place).await else {
            return false;
        };
        drop(self.run_job(jobs, claim, (place, given)));
        true
    }

    /// Runs the job of `claim` in `place`, in a task of its own, which gives what the run left.
    pub(super) fn run_job(
        self: &Arc<Self>,
        jobs: &Arc<Jobs>,
        claim: Claim,
        (place, given): (JobPlace, Given),
    ) -> JoinHandle<Option<Left>> {
        let (job_id, work) = (claim.job_id(), claim.work());
        jobs.own.send_modify(|own| {
            own.insert(job_id, place);
        });
        let jobs = Arc::clone(jobs);
        let running = Running {
            path: Arc::clone(self),
            jobs: Arc::clone(&jobs),
            claim: Arc::new(claim),
            job_id,
            work,
            place,
        };
        tokio::spawn(async move {
            // The task of the run is apart, so that whatever happens to it the job leaves `own`.
            let left = tokio::spawn(async move { running.run(given).await }).await;
            jobs.own.send_modify(|own| {
                own.remove(&job_id);
            });
            jobs.work.notify_one();
            left.ok()
        })
    }
}

/// One run of a job.
pub(super) struct Running {
    path: Arc<QueryPath>,
    pub(super) jobs: Arc<Jobs>,
    pub(super) claim: Arc<Claim>,
    pub(super) job_id: RequestId,
    work: JobWork,
    place: JobPlace,
}

/// The result of a run that started.
struct Started {
    stream: ResultStream,
    identity: Identity,
    keeping: Arc<Keeping>,
    format: ResultFormat,
}

impl Running {
    async fn run(self, mut given: Given) -> Left {
        let run = self.claim.run();
        if run > 1 {
            // The parts of the runs before it: the last pass of the job removes what stays.
            self.remove_parts(run - 1).await;
        }
        let left = given.left.take();
        let ended = match self.started(given).await {
            Ok(started) => self.store(started, left).await,
            Err(document) => Ended::Stopped(document),
        };
        let finished_at = self.jobs.clock.now_utc();
        let mut first_page = None;
        let phase = match ended {
            Ended::Stored(result, page) => {
                first_page = page;
                JobPhase::Succeeded {
                    started_at: self.claim.started_at(),
                    finished_at,
                    result: *result,
                    read_until: None,
                }
            }
            Ended::Stopped(error) if self.returns_to_queue(&error) => {
                self.queued_again().await;
                JobPhase::Queued { since: finished_at }
            }
            Ended::Stopped(error) => JobPhase::Stopped {
                started_at: Some(self.claim.started_at()),
                finished_at,
                cancelled: error.code.as_str() == ErrorCode::RecCancelled.text(),
                error,
            },
        };
        let record = self.finish(phase).await;
        Left { record, first_page }
    }

    /// Writes that the run ended with `phase`, and removes what nobody will read. The job after
    /// it, if it is still of this replica.
    async fn finish(&self, phase: JobPhase) -> Option<JobRecord> {
        let run = self.claim.run();
        let written = self.claim.finish(&phase).await;
        let is_kept = if written {
            matches!(phase, JobPhase::Succeeded { .. })
        } else {
            self.may_have_ended(run).await
        };
        if !is_kept {
            self.remove_parts(run).await;
        }
        if !written {
            return None;
        }
        if self.answers() && matches!(phase, JobPhase::Stopped { .. }) {
            // The client has the error of its request: there is no job.
            let _ = self.jobs.store.remove(self.job_id).await;
        }
        Some(self.claim.record().await)
    }

    /// Whether the run is that of the request that creates a set of pages, which answers with it
    /// (JOB-6.2a).
    pub(super) fn answers(&self) -> bool {
        self.place == JobPlace::Caller && matches!(self.work, JobWork::Pages(_))
    }

    /// Removes what the runs up to `run` stored, and nothing of a later one of another replica.
    async fn remove_parts(&self, run: u32) {
        let _ = self.jobs.store.remove_result(self.job_id, run).await;
    }

    /// Whether the job may have ended with the result of its run `run`, which this replica could
    /// not confirm: its parts stay then, and leave with the job.
    async fn may_have_ended(&self, run: u32) -> bool {
        let Ok(found) = self.jobs.store.find(self.job_id).await else {
            return true;
        };
        found.is_some_and(|found| {
            let phase = &found.record.phase;
            found.record.runs == run
                && matches!(phase, JobPhase::Succeeded { .. } | JobPhase::Expired { .. })
        })
    }

    /// What the job asks, `asked` if it was read, and who asks it.
    async fn request(&self, asked: Option<JobRequest>) -> Result<JobRequest, Box<ErrorDocument>> {
        let request = if let Some(asked) = asked {
            asked
        } else {
            let stored = self.jobs.store.request(self.job_id).await;
            stored
                .map_err(|error| self.failed(error.code()))?
                .ok_or_else(|| self.failed(ErrorCode::Internal))?
        };
        let mut identity = request.identity;
        if self.place == JobPlace::Background {
            identity.lane = background();
        }
        Ok(JobRequest {
            identity,
            ..request
        })
    }

    /// Stages 4 to 6 of the run and its start record.
    async fn started(&self, given: Given) -> Result<Started, Box<ErrorDocument>> {
        let (path, job_id) = (&self.path, self.job_id);
        let JobRequest {
            identity,
            door,
            request,
            pin,
        } = self.request(given.asked).await?;
        let received = given.received;
        let received = received.unwrap_or_else(|| path.received(job_id, door, Purpose::Query));
        let keeping = Arc::new(Keeping {
            work: self.work,
            most: self.jobs.settings.most(self.work),
            first_page: OnceLock::new(),
        });
        let format = request.result_format.unwrap_or(ResultFormat::Arrow);
        let admission = async {
            if self.work == JobWork::Batch {
                // The other limits admitted it when it came (API-5.1a).
                let admitted = path
                    .components
                    .limits
                    .admit_quota(&LimitedUser::of(&identity));
                admitted.map_err(|rejection| failures::limit(rejection, job_id))?;
            }
            let pin = match given.pin {
                Some(pin) => pin,
                None => collection::pin_again(&path.components, &pin, job_id).await?,
            };
            let question = Question::Pinned(Arc::new(request), Arc::new(pin), Arc::clone(&keeping));
            let unlimited = || Arc::new(ConcurrencySlot::new(Box::new(|| {})));
            let slot = given.slot.unwrap_or_else(unlimited);
            Ok(Admission::Runs(slot, question, Hold::default()))
        };
        match path.run_admitted(&received, &identity, admission).await {
            Ok(stream) => Ok(Started {
                stream,
                identity,
                keeping,
                format,
            }),
            Err(refused) => Err(path.refuse(&received, *refused).await),
        }
    }

    /// Stores the result of `started`, and keeps its receipt under the identifier of the job. The
    /// run ends before if the client that `left` tells of goes away.
    async fn store(&self, started: Started, left: Option<oneshot::Receiver<()>>) -> Ended {
        let Started {
            mut stream,
            identity,
            keeping,
            format,
        } = started;
        let renewing = Renewing::start(Arc::clone(&self.claim), &self.jobs, stream.stopper(), left);
        let stored = self.take_all(&mut stream, &keeping, format).await;
        drop(renewing);
        let stored = match stored {
            Ok(stored) => stored,
            Err(document) => return Ended::Stopped(document),
        };
        if !self.claim.holds().await {
            // Another replica runs it, and keeps the receipt of its own run.
            return Ended::Stopped(self.failed(ErrorCode::JobInterrupted));
        }
        let (path, receipt) = (&self.path, &stored.receipt);
        let kept = path.keep_job_receipt(self.job_id, &identity, receipt).await;
        if let Err(document) = kept {
            return Ended::Stopped(document);
        }
        let Completed {
            facts,
            cache_key,
            engine_version,
        } = stored.completed;
        let result = StoredResult {
            run: self.claim.run(),
            parts: stored.parts,
            stored_bytes: stored.bytes,
            rows: facts.rows,
            bytes: facts.bytes,
            fingerprint: facts.fingerprint,
            computed_at: facts.computed_at,
            plan_hash: facts.plan_hash,
            cache_key,
            engine_version,
            expires_at: self.jobs.expiry(self.work, self.claim.created_at()),
            segments: stored.segments,
        };
        Ended::Stored(Box::new(result), stored.first_page)
    }

    /// The fingerprint of some rows of a result with `columns`.
    pub(super) fn fingerprinter(
        &self,
        columns: &[ResultColumn],
    ) -> Result<Box<dyn ResultFingerprinter>, Box<ErrorDocument>> {
        let receipts = &self.path.components.receipts;
        let fingerprinter = receipts.fingerprinter(columns);
        fingerprinter.map_err(|_| self.failed(ErrorCode::Internal))
    }

    /// Whether the job goes on after `error`: this replica stops (JOB-2.3a), or the request that
    /// creates a set of pages reached the timeout of its lane, and the queue has room (JOB-6.2a).
    fn returns_to_queue(&self, error: &ErrorDocument) -> bool {
        let is = |code: &str| error.code.as_str() == code;
        let stops = *self.jobs.stopping.borrow() && is(ErrorCode::JobInterrupted.text());
        let timeout = is(ExecutionCode::TimeLimitExceeded.text());
        stops || (self.answers() && timeout && self.jobs.has_queue_room())
    }

    /// Writes that a request which was answered as it ran waits now. Its next run writes the
    /// status from then on.
    async fn queued_again(&self) {
        if self.answers() {
            let owner = self.claim.record().await.owner;
            let components = &self.path.components;
            Progress::wait_in_queue(components, self.job_id, owner).await;
        }
    }

    pub(super) fn failed(&self, code: ErrorCode) -> Box<ErrorDocument> {
        Box::new(failures::code(code, self.job_id))
    }
}
