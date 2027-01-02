//! Stage 7: one execution, for the request that began it and for those that joined it. Its batches
//! are counted, checked and fingerprinted once, gathered for the cache and for who waits, and
//! handed to the request that began it as they pass (REC-8.5, REC-9.1b, REC-11.4, LIM-6.2).

use std::sync::Arc;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_ports::{
    AdoptedPublication, Clock, CompiledPlan, Execution, ExecutionFailure, ExecutionLimits,
    ExecutionTurn, Executor, FingerprintFailure, LimitRejection, ManifestId, MemoryHold,
    ResultByteCount, ResultFacts, ResultFingerprinter, ResultGathering, SourceAnswer,
};
use arrow::array::RecordBatch;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, mpsc};

use super::super::failures;
use super::super::outlet::CHANNEL_CAPACITY;
use super::bytes::buffer_bytes;
use super::running::{Participation, Running, Waited};
use super::{ExecutionKey, Shareable, Sharing};

/// What is executed.
pub(in crate::query) struct Order {
    pub(in crate::query) clock: Arc<dyn Clock>,
    pub(in crate::query) executor: Arc<dyn Executor>,
    pub(in crate::query) plan: CompiledPlan,
    pub(in crate::query) publication: AdoptedPublication,
    pub(in crate::query) limits: ExecutionLimits,
    pub(in crate::query) fingerprinter: Box<dyn ResultFingerprinter>,
    /// What can be shared of its result.
    pub(in crate::query) shareable: Option<Shareable>,
    /// Its worker process and its places in the sources it reads (LIM-5, LIM-9), taken until the
    /// executor ends.
    pub(in crate::query) turn: ExecutionTurn,
}

/// Why an execution gave no result, for every request that takes part in it (REC-9.4).
#[derive(Debug, Clone)]
pub(in crate::query) enum Failure {
    /// The executor failed.
    Execution(ExecutionFailure),
    /// The result exceeds a limit (LIM-6.2).
    Limit(LimitRejection),
    /// The result does not have the columns of the plan (REC-8.5).
    SchemaMismatch,
    /// An unexpected failure (ERR-1.9).
    Unexpected,
}

impl Failure {
    /// The failure with the Accipiter code `code`.
    pub(in crate::query) const fn code(code: ErrorCode) -> Self {
        Self::Execution(ExecutionFailure::Accipiter(code))
    }

    /// Whether it is the failure with the Accipiter code `code`.
    pub(in crate::query) fn is(&self, code: ErrorCode) -> bool {
        matches!(self, Self::Execution(ExecutionFailure::Accipiter(own)) if *own == code)
    }

    /// Whether the executor reported that a pinned version no longer exists (EXD-4.7).
    pub(in crate::query) const fn is_version_expired(&self) -> bool {
        matches!(
            self,
            Self::Execution(
                ExecutionFailure::Accipiter(ErrorCode::ExdVersionExpired)
                    | ExecutionFailure::Engine {
                        code: ErrorCode::ExdVersionExpired,
                        ..
                    }
            )
        )
    }

    /// The error of the request `request_id` (REC-9.4).
    pub(in crate::query) fn document(&self, request_id: RequestId) -> ErrorDocument {
        match self {
            Self::Execution(failure) => failures::execution(failure, request_id),
            Self::Limit(rejection) => failures::limit(*rejection, request_id),
            Self::SchemaMismatch => failures::schema_mismatch(request_id),
            Self::Unexpected => failures::code(ErrorCode::Internal, request_id),
        }
    }
}

impl From<FingerprintFailure> for Failure {
    fn from(failure: FingerprintFailure) -> Self {
        match failure {
            FingerprintFailure::ResultSchemaMismatch => Self::SchemaMismatch,
            FingerprintFailure::Internal => Self::Unexpected,
        }
    }
}

/// One batch on its way to a client.
pub(in crate::query) struct PassedBatch {
    pub(in crate::query) batch: RecordBatch,
    /// Its bytes, as LIM-6.2 counts them.
    pub(in crate::query) bytes: u64,
    /// The memory of the cache it is in, if it was gathered.
    pub(in crate::query) hold: Option<MemoryHold>,
    /// Its place among the few that may wait for the client when they were not gathered.
    room: Option<OwnedSemaphorePermit>,
}

impl PassedBatch {
    /// The batch `batch` of `bytes` bytes, in the memory `hold`.
    pub(in crate::query) const fn held(batch: RecordBatch, bytes: u64, hold: MemoryHold) -> Self {
        Self {
            batch,
            bytes,
            hold: Some(hold),
            room: None,
        }
    }

    /// The batch `batch` of `bytes` bytes, in no memory of the cache.
    pub(in crate::query) const fn read(batch: RecordBatch, bytes: u64) -> Self {
        Self {
            batch,
            bytes,
            hold: None,
            room: None,
        }
    }

    /// Gives its place to the next one: the batch no longer waits for the client, but for the end
    /// of the result, whose rows are bounded (REC-2.8).
    pub(in crate::query) fn kept(self) -> Self {
        Self { room: None, ..self }
    }

    /// Gives its place to the next one, once the client took it.
    pub(in crate::query) fn taken(self) -> Option<MemoryHold> {
        drop(self.room);
        self.hold
    }
}

/// What the request that began an execution receives.
pub(in crate::query) enum Passed {
    /// The next batch.
    Batch(PassedBatch),
    /// The end of the execution: nothing follows it.
    End(Result<ResultFacts, Failure>),
}

/// What the request that began an execution reads until its end.
pub(in crate::query) type Computed = mpsc::UnboundedReceiver<Passed>;

/// Begins the execution of `order` that `first` registered. It goes on in a task of its own, so
/// that it outlives the request that began it while others wait (REC-9.3).
///
/// The channel has no capacity of its own: a batch that was gathered is counted in the memory of
/// the cache, and one that was not waits for one of [`CHANNEL_CAPACITY`] places.
pub(in crate::query) fn begin(
    sharing: &Arc<Sharing>,
    first: &Participation,
    order: Order,
) -> Computed {
    let (passed, computed) = mpsc::unbounded_channel();
    let gathering = match (sharing.cache(), &order.shareable, &first.key) {
        (Some(cache), Some(shareable), Some(_)) => {
            Some(cache.gather(&shareable.key, shareable.versions.stored().cloned()))
        }
        _ => None,
    };
    let end = End {
        sharing: Arc::clone(sharing),
        key: first.key.clone(),
        running: Arc::clone(&first.running),
        owed: true,
    };
    let passing = Passing {
        end,
        publication: order.publication.manifest_id().clone(),
        passed,
        places: Arc::new(Semaphore::new(CHANNEL_CAPACITY)),
        gathering,
        bytes: order.limits.result_byte_count(),
        rows: 0,
        failure: None,
        fingerprinter: order.fingerprinter,
    };
    let execution = Executing {
        executor: order.executor,
        plan: order.plan,
        publication: order.publication,
        limits: order.limits,
        turn: order.turn,
    };
    tokio::spawn(passing.run(execution, order.clock));
    computed
}

/// The end of an execution, whichever way it comes: nobody joins it any more, nobody goes on
/// waiting, and it stopped.
struct End {
    sharing: Arc<Sharing>,
    key: Option<ExecutionKey>,
    running: Arc<Running>,
    /// Whether the requests that wait still have to be told something.
    owed: bool,
}

impl End {
    /// Lets nobody else join the execution.
    fn close(&self) {
        self.sharing.close(self.key.as_ref(), &self.running);
    }

    /// Tells every request that waits what `ended` gives, once nobody else can join.
    fn tell(&mut self, ended: impl Fn() -> Waited) {
        self.close();
        self.owed = false;
        self.running.tell(ended);
    }

    /// Tells `failure` to every request that waits. When it is the expiry of `publication`, which
    /// the execution read, those that pinned another go on by themselves (REC-9.4).
    fn fail(&mut self, failure: &Failure, publication: &ManifestId) {
        if !failure.is_version_expired() {
            return self.tell(|| Waited::Failed(failure.clone()));
        }
        self.close();
        self.running
            .tell_readers(publication, || Waited::Failed(failure.clone()));
        self.stop_sharing();
    }

    /// The requests that wait go on by themselves, in their order (REC-9.1b).
    fn stop_sharing(&mut self) {
        self.close();
        self.owed = false;
        Running::next_turn(&self.running);
    }
}

impl Drop for End {
    fn drop(&mut self) {
        if self.owed {
            self.tell(|| Waited::Failed(Failure::Unexpected));
        }
        self.running.stop();
    }
}

/// What the thread of the executor needs.
struct Executing {
    executor: Arc<dyn Executor>,
    plan: CompiledPlan,
    publication: AdoptedPublication,
    limits: ExecutionLimits,
    turn: ExecutionTurn,
}

/// The passage of the batches of an execution.
struct Passing {
    end: End,
    /// The publication the execution reads.
    publication: ManifestId,
    passed: mpsc::UnboundedSender<Passed>,
    places: Arc<Semaphore>,
    /// What is gathered, while it can be shared.
    gathering: Option<Box<dyn ResultGathering>>,
    bytes: ResultByteCount,
    rows: u64,
    failure: Option<Failure>,
    fingerprinter: Box<dyn ResultFingerprinter>,
}

impl Passing {
    /// Runs `executing` to its end and tells it to every request that takes part.
    async fn run(mut self, executing: Executing, clock: Arc<dyn Clock>) {
        let plan_hash = executing.plan.facts.plan_hash.clone();
        let (batches, mut received) = mpsc::channel(CHANNEL_CAPACITY);
        let execution = self.execute(executing, batches);
        while let Some(batch) = received.recv().await {
            self.take(batch).await;
        }
        let outcome = execution.await;
        let computed_at = clock.now_utc();
        let ended = match (self.failure.take(), outcome) {
            (Some(failure), _) => Err(failure),
            (None, Err(_)) => Err(Failure::Unexpected),
            (None, Ok(Err(failure))) => Err(Failure::Execution(failure)),
            (None, Ok(Ok(()))) => Ok(ResultFacts {
                rows: self.rows,
                bytes: self.bytes.counted(),
                fingerprint: self.fingerprinter.finish(),
                computed_at,
                plan_hash,
            }),
        };
        self.conclude(ended);
    }

    /// Runs the executor on a blocking thread; its batches come through `batches`. Its turn begins
    /// and ends with it (LIM-4.4a), and tells whether the sources answered (LIM-9.2, LIM-9.3).
    fn execute(
        &self,
        mut executing: Executing,
        batches: mpsc::Sender<RecordBatch>,
    ) -> tokio::task::JoinHandle<Result<(), ExecutionFailure>> {
        let cancellation = self.end.running.cancellation.clone();
        tokio::task::spawn_blocking(move || {
            let execution = Execution {
                plan: &executing.plan,
                publication: &executing.publication,
                limits: &executing.limits,
                cancellation: &cancellation,
            };
            executing.turn.begin();
            let mut gave_data = false;
            let outcome = executing.executor.execute(&execution, &mut |batch| {
                gave_data = true;
                if batches.blocking_send(batch).is_err() {
                    cancellation.cancel();
                }
            });
            executing.turn.end(SourceAnswer::of(&outcome, gave_data));
            outcome
        })
    }

    /// Takes `batch`: it is counted, checked, fingerprinted and gathered, then handed to the
    /// request that began the execution. Once the result failed, batches are dropped while the
    /// execution stops.
    async fn take(&mut self, batch: RecordBatch) {
        if self.failure.is_some() {
            return;
        }
        let bytes = buffer_bytes(&batch);
        if let Err(failure) = self.check(&batch, bytes) {
            self.failure = Some(failure);
            self.end.running.cancellation.cancel();
            return;
        }
        let passed = match self.gather(&batch, bytes) {
            Some(gathered) => gathered,
            None => PassedBatch {
                batch,
                bytes,
                hold: None,
                room: Arc::clone(&self.places).acquire_owned().await.ok(),
            },
        };
        // The request that began the execution may have gone.
        let _ = self.passed.send(Passed::Batch(passed));
    }

    fn check(&mut self, batch: &RecordBatch, bytes: u64) -> Result<(), Failure> {
        self.bytes.count_batch(bytes).map_err(Failure::Limit)?;
        self.fingerprinter.add(batch)?;
        let rows = u64::try_from(batch.num_rows()).unwrap_or(u64::MAX);
        self.rows = self.rows.saturating_add(rows);
        Ok(())
    }

    /// Gathers `batch`, while the result can be shared.
    fn gather(&mut self, batch: &RecordBatch, bytes: u64) -> Option<PassedBatch> {
        let gathered = self.gathering.as_mut()?.add(batch, bytes);
        if gathered.is_none() {
            self.gathering = None;
            self.end.stop_sharing();
        }
        gathered.map(|gathered| PassedBatch::held(gathered.batch, gathered.bytes, gathered.hold))
    }

    /// Tells `ended` to every request that takes part. The result is stored before the execution
    /// is closed, so that whoever comes next finds one or the other.
    fn conclude(mut self, ended: Result<ResultFacts, Failure>) {
        if let Some(gathering) = self.gathering.take() {
            match &ended {
                Ok(facts) => match gathering.finish(facts.clone()) {
                    Some(result) => self.end.tell(|| Waited::Complete(Arc::clone(&result))),
                    None => self.end.stop_sharing(),
                },
                Err(failure) => self.end.fail(failure, &self.publication),
            }
        }
        let _ = self.passed.send(Passed::End(ended));
    }
}
