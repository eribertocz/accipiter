//! Stages 6 and 7 of a started request: its result comes from the cache, from the execution of an
//! identical request, or from its own (REC-7, REC-8, REC-9), and passes to its client.

use std::sync::Arc;

use accipiter_contracts::codes::{ErrorCode, ExecutionCode};
use accipiter_ports::{
    CachedResult, ExecutionFailure, ExecutionTurn, ResultFacts, ResultFingerprinter,
};

use super::super::admission::Admitted;
use super::super::progress::Progress;
use super::super::sharing::{
    self, Computed, Failure, Joined, LookedUp, Order, Participation, Passed, PassedBatch,
    Shareable, Shared, Turn, Waited, Waiting,
};
use super::super::timings::Stage;
use super::Run;
use super::ending::timed;
use super::passage::Passage;

/// A complete result that passed to its client.
pub(super) struct Obtained {
    /// Its facts, computed with it.
    pub(super) facts: ResultFacts,
    /// Whether it came from the cache (REC-7.3).
    pub(super) cache: bool,
    /// Whether another request executed it (REC-9.2).
    pub(super) shared: bool,
}

/// Why a request obtained no complete result.
pub(super) enum Stopped {
    /// It failed.
    Failed(Failure),
    /// It withdrew: its client went away or takes nothing, or it was cancelled (REC-12.1, API-6.2,
    /// LIM-7.3).
    Withdrawn,
}

impl From<Failure> for Stopped {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Execution(ExecutionFailure::Cancelled) => Self::Withdrawn,
            failure => Self::Failed(failure),
        }
    }
}

/// What a request obtained from another.
enum FromAnother {
    /// The complete result.
    Obtained(Obtained),
    /// Nothing: it goes on by itself (REC-9.1b).
    Alone(Turn),
}

/// One request obtaining its result.
pub(super) struct Obtaining<'a, 'b> {
    pub(super) run: &'a Run<'a>,
    pub(super) started: &'a Admitted,
    pub(super) passage: &'a mut Passage<'b>,
    pub(super) progress: &'a mut Progress,
}

impl Obtaining<'_, '_> {
    /// Looks the result up, waits for the execution that computes it, or executes it in its turn,
    /// and passes it to the client.
    ///
    /// # Errors
    ///
    /// The failure of the execution, a limit of who asks, or the withdrawal of the request.
    pub(super) async fn result(
        mut self,
        fingerprinter: Box<dyn ResultFingerprinter>,
    ) -> Result<Obtained, Stopped> {
        let (run, started) = (self.run, self.started);
        if let Some(collected) = started.question.collected() {
            return self.collected(collected, fingerprinter).await;
        }
        let LookedUp { shareable, stored } =
            sharing::look_up(run.components, run.sharing, started).await;
        if let Some(stored) = stored {
            return self.stored(&stored).await;
        }
        if let Some(shared) = run.sharing.find(shareable.as_ref(), &started.limits) {
            return match self.shared(shared).await? {
                FromAnother::Obtained(obtained) => Ok(obtained),
                FromAnother::Alone(alone) => self.alone(fingerprinter, alone).await,
            };
        }
        let granted = self.turn(None).await?;
        // A request that waited looks again: another may have computed the same meanwhile, and
        // then its turn goes to the next one (LIM-3.4a).
        if granted.waited
            && let Some(stored) = sharing::look_up(run.components, run.sharing, started)
                .await
                .stored
        {
            drop(granted);
            return self.stored(&stored).await;
        }
        match run.sharing.join(shareable.as_ref(), &started.limits) {
            Joined::First(participation) => {
                let order = self.order(fingerprinter, shareable, granted.turn);
                self.execute(participation, order).await
            }
            Joined::Shared(shared) => {
                drop(granted);
                match self.shared(shared).await? {
                    FromAnother::Obtained(obtained) => Ok(obtained),
                    FromAnother::Alone(alone) => self.alone(fingerprinter, alone).await,
                }
            }
        }
    }

    /// Obtains what another request computed or computes.
    async fn shared(&mut self, shared: Shared) -> Result<FromAnother, Stopped> {
        let (participation, waiting) = match shared {
            Shared::Stored(stored) => {
                return Ok(FromAnother::Obtained(self.stored(&stored).await?));
            }
            Shared::Waiting(participation, waiting) => (participation, waiting),
        };
        let stage = timed(self.run.components, self.started, Stage::Execute);
        self.progress.running().await;
        match self.wait(participation, waiting).await? {
            Waited::Complete(result) => {
                drop(stage);
                self.pass_whole(&result).await?;
                Ok(FromAnother::Obtained(Obtained {
                    facts: result.facts.clone(),
                    cache: false,
                    shared: true,
                }))
            }
            Waited::Failed(failure) => Err(failure.into()),
            Waited::Alone(alone) => Ok(FromAnother::Alone(alone)),
        }
    }

    /// Executes a request whose result cannot be shared, with a normal turn that it asks for in
    /// the order in which those that waited came: `alone` (REC-9.1b).
    async fn alone(
        &mut self,
        fingerprinter: Box<dyn ResultFingerprinter>,
        alone: Turn,
    ) -> Result<Obtained, Stopped> {
        let granted = self.turn(Some(alone)).await?;
        let order = self.order(fingerprinter, None, granted.turn);
        self.execute(self.run.sharing.alone(), order).await
    }

    /// Passes `result`, of the cache (REC-7.3).
    async fn stored(&mut self, result: &Arc<CachedResult>) -> Result<Obtained, Stopped> {
        self.pass_whole(result).await?;
        Ok(Obtained {
            facts: result.facts.clone(),
            cache: true,
            shared: false,
        })
    }

    /// Whether the publication of the request can still be read, as its execution would find
    /// (CCH-1.1, EXD-4.7).
    fn is_readable(&self) -> bool {
        let now = self.run.components.clock.now_utc();
        let manifest = self.started.publication.manifest();
        manifest.is_none_or(|manifest| now <= manifest.readable_until)
    }

    /// Passes the complete `result`, once the publication of the request can still be read
    /// (CCH-1.1) and the limits of who asks admit it (CCH-2.4a).
    async fn pass_whole(&mut self, result: &Arc<CachedResult>) -> Result<(), Stopped> {
        if !self.is_readable() {
            return Err(Failure::code(ErrorCode::ExdVersionExpired).into());
        }
        self.passage.admit_stored(result, &self.started.limits)?;
        for batch in &result.batches {
            let hold = batch.hold.clone();
            self.send(PassedBatch::held(batch.batch.clone(), batch.bytes, hold))
                .await?;
        }
        self.passage.all_taken().await
    }

    /// Waits for the execution another request began, at most the timeout of this one, which runs
    /// while it waits (REC-9.1a). It leaves the execution when it stops waiting (REC-9.3).
    async fn wait(
        &self,
        participation: Participation,
        waiting: Waiting,
    ) -> Result<Waited, Stopped> {
        let stopped = tokio::select! {
            biased;
            () = self.run.withdrawal.withdrawn() => Stopped::Withdrawn,
            waited = waiting.ended() => return Ok(waited),
            () = tokio::time::sleep(self.started.limits.timeout()) => {
                let failure = ExecutionFailure::Execution(ExecutionCode::TimeLimitExceeded);
                Failure::Execution(failure).into()
            }
        };
        participation.withdraw().await;
        Err(stopped)
    }

    /// Executes `order` as the request that begins it, and passes its batches as they come.
    async fn execute(
        &mut self,
        participation: Participation,
        order: Order,
    ) -> Result<Obtained, Stopped> {
        let stage = timed(self.run.components, self.started, Stage::Execute);
        let computed = sharing::begin(self.run.sharing, &participation, order);
        self.progress.running().await;
        match self.pass(computed).await {
            Ok(facts) => {
                drop((stage, participation));
                while self.passage.is_behind() {
                    self.passage.forward_when_room().await?;
                    self.delivered().await;
                }
                for batch in self.passage.held() {
                    self.send(batch).await?;
                }
                self.passage.all_taken().await?;
                Ok(Obtained {
                    facts,
                    cache: false,
                    shared: false,
                })
            }
            Err(stopped) => {
                participation.withdraw().await;
                Err(stopped)
            }
        }
    }

    /// Passes the batches of `computed` until its end, and meanwhile those that wait in the spool
    /// as the client takes them (LIM-7.1).
    async fn pass(&mut self, mut computed: Computed) -> Result<ResultFacts, Stopped> {
        loop {
            let passed = tokio::select! {
                biased;
                () = self.run.withdrawal.withdrawn() => return Err(Stopped::Withdrawn),
                passed = computed.recv() => passed,
                room = self.passage.room(), if self.passage.is_behind() => {
                    self.passage.forward(room?).await?;
                    self.delivered().await;
                    continue;
                }
            };
            match passed {
                Some(Passed::Batch(batch)) => {
                    self.passage.take(batch).await?;
                    self.delivered().await;
                }
                Some(Passed::End(ended)) => return Ok(ended?),
                None => return Err(Failure::Unexpected.into()),
            }
        }
    }

    pub(super) async fn send(&mut self, batch: PassedBatch) -> Result<(), Stopped> {
        self.passage.send(batch).await?;
        self.delivered().await;
        Ok(())
    }

    /// Keeps in the status what was handed to the client (API-6.1).
    pub(super) async fn delivered(&mut self) {
        let (rows, bytes) = (self.passage.sent_rows(), self.passage.sent_bytes());
        self.progress.delivered(rows, bytes).await;
    }

    /// The execution of this request.
    fn order(
        &self,
        fingerprinter: Box<dyn ResultFingerprinter>,
        shareable: Option<Shareable>,
        turn: ExecutionTurn,
    ) -> Order {
        let started = self.started;
        Order {
            clock: Arc::clone(&self.run.components.clock),
            executor: Arc::clone(&started.executor),
            plan: started.plan.clone(),
            publication: started.publication.clone(),
            limits: started.limits,
            fingerprinter,
            shareable,
            turn,
        }
    }
}
