//! Running a job: its request goes through the stages of a query in the lane `background`, with
//! the identity of who created it and what it pinned (JOB-1.1, JOB-1.2), and the work place takes
//! its batches as a client would. Its receipt is issued once every part is stored.

use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::{RequestId, SignedReceipt};
use accipiter_ports::{
    ConcurrencySlot, FoundJob, Identity, JobPhase, JobRequest, StoreError, StoredResult,
};

use super::super::admission::Admission;
use super::super::idempotency::Hold;
use super::super::outlet::{Completed, Next};
use super::super::question::Question;
use super::super::stream::{ResultItem, ResultStream};
use super::super::withdrawal::Withdrawal;
use super::super::{QueryPath, failures};
use super::claim::{Claim, NotWritten};
use super::storing::PartWriter;
use super::{Jobs, after, background, collection};

/// How a run ended.
enum Ended {
    /// Its whole result is stored.
    Stored(StoredResult),
    /// It failed, or was cancelled.
    Stopped(Box<ErrorDocument>),
}

/// What a run stored.
struct Stored {
    completed: Completed,
    receipt: SignedReceipt,
    parts: u64,
    bytes: u64,
}

impl QueryPath {
    /// Takes the queued job `found`, unless another replica does it first, and runs it in a task
    /// of its own (JOB-2.2a). Whether this replica took it.
    pub(super) async fn take_job(self: &Arc<Self>, jobs: &Arc<Jobs>, found: FoundJob) -> bool {
        let job_id = found.record.job_id;
        let claim = Claim::take(jobs, found).await;
        let Ok(Some(claim)) = claim else {
            return false;
        };
        jobs.own.send_modify(|own| {
            own.insert(job_id);
        });
        let (path, jobs) = (Arc::clone(self), Arc::clone(jobs));
        tokio::spawn(async move {
            let running = Running {
                path: Arc::clone(&path),
                jobs: Arc::clone(&jobs),
                claim: Arc::new(claim),
                job_id,
            };
            // The task of the run is apart, so that whatever happens to it the job leaves `own`.
            let _ = tokio::spawn(async move { running.run().await }).await;
            jobs.own.send_modify(|own| {
                own.remove(&job_id);
            });
            jobs.work.notify_one();
        });
        true
    }
}

/// One run of a job.
struct Running {
    path: Arc<QueryPath>,
    jobs: Arc<Jobs>,
    claim: Arc<Claim>,
    job_id: RequestId,
}

impl Running {
    async fn run(self) {
        let run = self.claim.run();
        if run > 1 {
            // The parts of the runs before it: the last pass of the job removes what stays.
            self.remove_parts(run - 1).await;
        }
        let ended = match self.started().await {
            Ok((stream, identity)) => self.store(stream, &identity).await,
            Err(document) => Ended::Stopped(document),
        };
        let phase = match ended {
            Ended::Stored(result) => JobPhase::Succeeded {
                started_at: self.claim.started_at(),
                finished_at: self.jobs.clock.now_utc(),
                result,
                read_until: None,
            },
            Ended::Stopped(error) if self.returns_to_queue(&error) => JobPhase::Queued {
                since: self.jobs.clock.now_utc(),
            },
            Ended::Stopped(error) => JobPhase::Stopped {
                started_at: Some(self.claim.started_at()),
                finished_at: self.jobs.clock.now_utc(),
                cancelled: error.code.as_str() == ErrorCode::RecCancelled.text(),
                error,
            },
        };
        let has_result = matches!(phase, JobPhase::Succeeded { .. });
        let is_kept = if self.claim.finish(&phase).await {
            has_result
        } else {
            self.may_have_ended(run).await
        };
        if !is_kept {
            self.remove_parts(run).await;
        }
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

    /// What the job asks, and who asks it.
    async fn request(&self) -> Result<JobRequest, Box<ErrorDocument>> {
        let stored = self.jobs.store.request(self.job_id).await;
        let request = stored
            .map_err(|error| self.failed(error.code()))?
            .ok_or_else(|| self.failed(ErrorCode::Internal))?;
        let identity = Identity {
            lane: background(),
            ..request.identity
        };
        Ok(JobRequest {
            identity,
            ..request
        })
    }

    /// Stages 4 to 6 of the run and its start record. Its result, and who asks it.
    async fn started(&self) -> Result<(ResultStream, Identity), Box<ErrorDocument>> {
        let (path, job_id) = (&self.path, self.job_id);
        let JobRequest {
            identity,
            door,
            request,
            pin,
        } = self.request().await?;
        let received = path.received(job_id, door, Purpose::Query);
        let admission = async {
            let pin = collection::pin_again(&path.components, &pin, job_id).await?;
            let question = Question::Pinned(Arc::new(request), Arc::new(pin));
            let slot = Arc::new(ConcurrencySlot::new(Box::new(|| {})));
            Ok(Admission::Runs(slot, question, Hold::default()))
        };
        match path.run_admitted(&received, &identity, admission).await {
            Ok(stream) => Ok((stream, identity)),
            Err(refused) => Err(path.refuse(&received, *refused).await),
        }
    }

    /// Stores what `stream` gives, and keeps its receipt under the identifier of the job.
    async fn store(&self, mut stream: ResultStream, identity: &Identity) -> Ended {
        let renewing = Renewing::start(Arc::clone(&self.claim), &self.jobs, stream.stopper());
        let stored = self.take_all(&mut stream).await;
        drop(renewing);
        let Stored {
            completed:
                Completed {
                    facts,
                    cache_key,
                    engine_version,
                },
            receipt,
            parts,
            bytes,
        } = match stored {
            Ok(stored) => stored,
            Err(document) => return Ended::Stopped(document),
        };
        if !self.claim.holds().await {
            // Another replica runs it, and keeps the receipt of its own run.
            return Ended::Stopped(self.failed(ErrorCode::JobInterrupted));
        }
        let kept = self
            .path
            .keep_job_receipt(self.job_id, identity, &receipt)
            .await;
        if let Err(document) = kept {
            return Ended::Stopped(document);
        }
        Ended::Stored(StoredResult {
            run: self.claim.run(),
            parts,
            stored_bytes: bytes,
            rows: facts.rows,
            bytes: facts.bytes,
            fingerprint: facts.fingerprint,
            computed_at: facts.computed_at,
            plan_hash: facts.plan_hash,
            cache_key,
            engine_version,
            expires_at: after(self.jobs.clock.now_utc(), self.jobs.settings.result_ttl),
        })
    }

    /// Takes every item of `stream`: each part is stored as it fills, and the last one before the
    /// delivery knows that its batches were taken, so that no receipt exists without its result.
    async fn take_all(&self, stream: &mut ResultStream) -> Result<Stored, Box<ErrorDocument>> {
        let (mut writer, mut storing) = (PartWriter::new(), Parts::default());
        loop {
            let item = match stream.next_or_all_given().await {
                Next::Item(item) => item,
                Next::AllGiven => {
                    let last = writer.finish().map(|()| writer.last_part());
                    self.put(last, &mut storing, stream).await;
                    if !storing.failed {
                        stream.all_taken();
                    }
                    // Nothing follows but the receipt or an error.
                    stream.next_ahead().await
                }
            };
            match item {
                Some(ResultItem::Batch(batch)) => {
                    self.claim
                        .count_rows(u64::try_from(batch.num_rows()).unwrap_or(u64::MAX));
                    let added = writer.add(&batch);
                    self.put(added.map(|()| None), &mut storing, stream).await;
                    while let Some(part) = writer.whole_part() {
                        self.put(Ok(Some(part)), &mut storing, stream).await;
                    }
                }
                Some(ResultItem::Receipt(receipt)) => {
                    let completed = stream.completed();
                    let completed = completed.ok_or_else(|| self.failed(ErrorCode::Internal))?;
                    return Ok(Stored {
                        completed,
                        receipt,
                        parts: storing.count,
                        bytes: storing.bytes,
                    });
                }
                Some(ResultItem::Error(document)) => return Err(Box::new(document)),
                Some(ResultItem::Moved(_)) | None => {
                    return Err(self.failed(ErrorCode::Internal));
                }
            }
        }
    }

    /// Stores `part`, if there is one. When it cannot, the execution is cancelled and ends with
    /// the code of why.
    async fn put(
        &self,
        part: Result<Option<Vec<u8>>, arrow::error::ArrowError>,
        storing: &mut Parts,
        stream: &ResultStream,
    ) {
        if storing.failed {
            return;
        }
        let stored = match part {
            Ok(None) => return,
            Ok(Some(part)) => self.put_part(part, storing).await,
            Err(_) => Err(ErrorCode::Internal),
        };
        if let Err(code) = stored {
            storing.failed = true;
            stream.stopper().fail(code);
        }
    }

    async fn put_part(&self, part: Vec<u8>, storing: &mut Parts) -> Result<(), ErrorCode> {
        let bytes = u64::try_from(part.len()).unwrap_or(u64::MAX);
        self.claim.reserve(bytes).await?;
        let (store, run) = (&self.jobs.store, self.claim.run());
        let written = store
            .write_part(self.job_id, run, storing.count, part)
            .await;
        written.map_err(|error| match error {
            StoreError::Full => ErrorCode::JobStorageFull,
            StoreError::Unavailable => error.code(),
        })?;
        storing.count += 1;
        storing.bytes = storing.bytes.saturating_add(bytes);
        Ok(())
    }

    /// Whether `error` ended the run only because this replica stops (JOB-2.3a).
    fn returns_to_queue(&self, error: &ErrorDocument) -> bool {
        *self.jobs.stopping.borrow() && error.code.as_str() == ErrorCode::JobInterrupted.text()
    }

    fn failed(&self, code: ErrorCode) -> Box<ErrorDocument> {
        Box::new(failures::code(code, self.job_id))
    }
}

/// The parts stored so far.
#[derive(Default)]
struct Parts {
    count: u64,
    bytes: u64,
    /// Whether one could not be stored: the rest of the result is dropped.
    failed: bool,
}

/// Renews the state of a job while it runs, and cancels its execution when this replica lost it
/// or stops (JOB-2.3a), until it is dropped.
struct Renewing(tokio::task::JoinHandle<()>);

impl Renewing {
    fn start(claim: Arc<Claim>, jobs: &Arc<Jobs>, stopper: Withdrawal) -> Self {
        let every = jobs.settings.times.renew;
        let mut stopping = jobs.stopping.subscribe();
        Self(tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = tokio::time::sleep(every) => {
                        if claim.renew().await == Err(NotWritten::Lost) {
                            break;
                        }
                    }
                    () = async { drop(stopping.wait_for(|stopping| *stopping).await) } => break,
                }
            }
            stopper.fail(ErrorCode::JobInterrupted);
        }))
    }
}

impl Drop for Renewing {
    fn drop(&mut self) {
        self.0.abort();
    }
}
