//! Stages 3 to 6 of a data request and its start record: limit, pin, compile, choose the
//! executor, then record the start before anything executes (REC-4, REC-5, REC-6, REC-11.2).
//!
//! Stages 4 to 6 and the start record are [`prepare`], which the retry of a request without a
//! ticket runs again with the turn of stage 3 it already holds (SES-7.5).

use std::sync::Arc;

use accipiter_contracts::RequestId;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::ResultFormat;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::request::Request;
use accipiter_ports::{
    AdoptedPublication, AskedFilter, CompileFailure, CompileRequest, CompiledPlan, ConcurrencySlot,
    ExecutionLimits, Executor, Identity, LimitedUser, PlanFacts, RecordPosition, RequestContext,
    RequestOutcome, ResultFingerprinter,
};

use super::pinning::Pin;
use super::progress::Progress;
use super::question::Question;
use super::records::{self, PinnedFacts};
use super::refusal::{Refusal, Refused};
use super::start_record::{Start, record_start};
use super::stream::ResultStream;
use super::{DataComponents, QueryPath, Received, Stage, delivery, failures};

/// A request that passed stages 3 to 6 and whose start record is written (REC-11.2).
pub(super) struct Started {
    /// What the delivery reads.
    pub(super) admitted: Admitted,
    /// The fingerprint of its result (REC-11.4).
    pub(super) fingerprinter: Box<dyn ResultFingerprinter>,
    /// Held until the request ends (LIM-4.3).
    pub(super) slot: ConcurrencySlot,
}

/// What the delivery of a started request reads.
pub(super) struct Admitted {
    pub(super) received: Received,
    pub(super) identity: Identity,
    pub(super) question: Question,
    pub(super) context: RequestContext,
    pub(super) pinned: PinnedFacts,
    pub(super) publication: AdoptedPublication,
    pub(super) plan: CompiledPlan,
    pub(super) executor: Arc<dyn Executor>,
    pub(super) limits: ExecutionLimits,
    pub(super) start_record: RecordPosition,
    pub(super) format: ResultFormat,
    /// Whether this attempt may be retried under SES-7.5: the first attempt of a request
    /// without a ticket.
    pub(super) retriable: bool,
}

/// Which attempt of a request is prepared (SES-7.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Attempt {
    /// The first attempt.
    First,
    /// The one retry of a request without a ticket.
    Retry,
}

impl Attempt {
    /// Whether this attempt of `question`, which pinned `facts`, may be retried (SES-7.5).
    fn is_retriable(self, question: &Question, facts: &PinnedFacts) -> bool {
        self == Self::First && facts.session_id.is_none() && question.follows_the_current_state()
    }
}

impl QueryPath {
    /// Runs `request` of the caller `identity`, already received and identified (stages 3 to
    /// 10 of REC-4), whose status is kept from the start (API-6.1). The SQL and the parameters
    /// of the plan go to the executor unchanged (REC-1.3); no field of the plan reaches the
    /// client (REC-6.5).
    ///
    /// # Errors
    ///
    /// The error document of the first stage that fails, with the `request_id`; the request is
    /// recorded with its exact code (REC-11.1).
    pub async fn query(
        &self,
        received: &Received,
        identity: &Identity,
        request: &Request,
    ) -> Result<ResultStream, Box<ErrorDocument>> {
        let question = || Ok(Question::Client(Arc::new(request.clone())));
        match self.run(received, identity, question).await {
            Ok(stream) => Ok(stream),
            Err(refused) => Err(self.refuse(received, *refused).await),
        }
    }

    /// Records that `received` was `refused`, and gives its error document.
    pub(super) async fn refuse(&self, received: &Received, refused: Refused) -> Box<ErrorDocument> {
        let Refused {
            refusal,
            context,
            mut progress,
        } = refused;
        if !self
            .refusal_grouped(received, &refusal.document, &context)
            .await
        {
            self.record_quietly(&refusal.record(received, context))
                .await;
        }
        progress
            .end(RequestOutcome::Failed(refusal.document.clone()))
            .await;
        refusal.document
    }

    /// Runs what `question` gives, once the limits admit the request, and keeps its status from
    /// the start (API-6.1).
    ///
    /// # Errors
    ///
    /// What refused the request before it started, not recorded yet.
    pub(super) async fn run(
        &self,
        received: &Received,
        identity: &Identity,
        question: impl FnOnce() -> Result<Question, Refusal>,
    ) -> Result<ResultStream, Box<Refused>> {
        let admission = || Ok((self.limit(received, identity)?, question()?));
        self.run_admitted(received, identity, admission).await
    }

    /// Runs the question that `admission` gives, with the slot it holds until the request ends,
    /// and keeps its status from the start (API-6.1).
    ///
    /// # Errors
    ///
    /// As [`Self::run`].
    pub(super) async fn run_admitted(
        &self,
        received: &Received,
        identity: &Identity,
        admission: impl FnOnce() -> Result<(ConcurrencySlot, Question), Refusal>,
    ) -> Result<ResultStream, Box<Refused>> {
        let mut context = records::context(received, Some(identity));
        let mut progress = Progress::new(&self.components, received.request_id, identity);
        progress.running().await;
        match self
            .admit(received, identity, admission, &mut context)
            .await
        {
            Ok(started) => Ok(delivery::start(
                Arc::clone(&self.components),
                started,
                progress,
                self.deliveries.begin(),
            )),
            Err(refusal) => Err(Box::new(Refused {
                refusal,
                context,
                progress,
            })),
        }
    }

    async fn admit(
        &self,
        received: &Received,
        identity: &Identity,
        admission: impl FnOnce() -> Result<(ConcurrencySlot, Question), Refusal>,
        context: &mut RequestContext,
    ) -> Result<Started, Refusal> {
        let (slot, question) = admission()?;
        let (admitted, fingerprinter) = prepare(
            &self.components,
            received,
            identity,
            &question,
            context,
            Attempt::First,
        )
        .await?;
        Ok(Started {
            admitted,
            fingerprinter,
            slot,
        })
    }

    /// Stage 3 of `received`: the requests per minute and the simultaneous requests of
    /// `identity`, before anything is pinned or compiled (REC-4.3, LIM-3.1). The slot is held
    /// until the request ends (LIM-4.3).
    ///
    /// # Errors
    ///
    /// The document of the limit that refused, with when to retry (LIM-1.3).
    pub(super) fn limit(
        &self,
        received: &Received,
        identity: &Identity,
    ) -> Result<ConcurrencySlot, Box<ErrorDocument>> {
        let user = LimitedUser::of(identity);
        let limits = &self.components.limits;
        let refused = |rejection| Box::new(failures::limit(rejection, received.request_id));
        let _stage = self.time(received, Stage::Limit);
        limits.admit_rate(&user).map_err(refused)?;
        limits.admit_concurrent(&user).map_err(refused)
    }
}

/// Stages 4 to 6 of `question` and its start record: pin, compile, choose the executor and
/// write the start record before anything executes (REC-5, REC-6, REC-11.2). Once the ticket
/// passes its checks, `context` carries its session for every later record (SES-2.8).
///
/// # Errors
///
/// The refusal of the first stage that fails.
pub(super) async fn prepare(
    components: &DataComponents,
    received: &Received,
    identity: &Identity,
    question: &Question,
    context: &mut RequestContext,
    attempt: Attempt,
) -> Result<(Admitted, Box<dyn ResultFingerprinter>), Refusal> {
    let stage = received.timings.start(Stage::Pin, &components.clock);
    let pinned = question
        .pin(components, identity, received, context)
        .await?;
    drop(stage);
    let asker = Asker {
        components,
        received,
        identity,
        question,
        context,
        attempt,
    };
    let model = pinned.facts.model.clone();
    asker.admitted(pinned).await.map_err(|refusal| Refusal {
        model: Some(model),
        ..refusal
    })
}

/// A request whose stage 4 passed, and who asks it.
struct Asker<'a> {
    components: &'a DataComponents,
    received: &'a Received,
    identity: &'a Identity,
    question: &'a Question,
    context: &'a RequestContext,
    attempt: Attempt,
}

impl Asker<'_> {
    /// Stages 5 and 6 over `pinned`, and the start record.
    async fn admitted(
        self,
        pinned: Pin,
    ) -> Result<(Admitted, Box<dyn ResultFingerprinter>), Refusal> {
        let Self {
            components,
            received,
            identity,
            question,
            context,
            attempt,
        } = self;
        let request_id = received.request_id;
        let request = &question
            .request(components, identity, &pinned, request_id)
            .await?;
        let (plan, filters) = compile(components, received, identity, request, &pinned).await?;
        let facts = &plan.facts;
        let executor = executor_of(components, facts, request_id)?;
        let fingerprinter = components
            .receipts
            .fingerprinter(&facts.result_schema)
            .map_err(|_| failures::schema_mismatch(request_id))?;
        let limits = components
            .limits
            .execution_limits(&LimitedUser::of(identity), facts.limits);
        let start = Start {
            context,
            identity,
            request,
            pinned: &pinned.facts,
            plan: &plan,
            filters: &filters,
        };
        let start_record = record_start(components, &start).await?;
        let retriable = attempt.is_retriable(question, &pinned.facts);
        let admitted = Admitted {
            received: received.clone(),
            identity: identity.clone(),
            question: question.clone(),
            context: context.clone(),
            pinned: pinned.facts,
            publication: pinned.publication,
            plan,
            executor,
            limits,
            start_record,
            format: request.result_format.unwrap_or(ResultFormat::Arrow),
            retriable,
        };
        Ok((admitted, fingerprinter))
    }
}

/// The executor of the dialect and the data source of the plan.
fn executor_of(
    components: &DataComponents,
    facts: &PlanFacts,
    request_id: RequestId,
) -> Result<Arc<dyn Executor>, Refusal> {
    components
        .executors
        .iter()
        .find(|executor| executor.serves(&facts.dialect, &facts.data_source))
        .cloned()
        .ok_or_else(|| failures::code(ErrorCode::RecNoExecutor, request_id).into())
}

/// Stage 5: the question goes to the compiler unchanged, with what stage 4 pinned (REC-6.1);
/// the compiler also gives the members of `asked.filters` of the plan (AUD-4.11).
async fn compile(
    components: &DataComponents,
    received: &Received,
    identity: &Identity,
    request: &Request,
    pinned: &Pin,
) -> Result<(CompiledPlan, Vec<AskedFilter>), Refusal> {
    let request_id = received.request_id;
    let stage = received.timings.start(Stage::Compile, &components.clock);
    let compile_request = CompileRequest {
        model: &pinned.model,
        publication: &pinned.publication,
        question: &request.form,
        time_zone: &pinned.facts.time_zone,
        reference_time: &pinned.facts.reference_time,
        identity,
    };
    components.compiler.prepare(&compile_request).await;
    let compiled = components
        .compiler
        .compile(&compile_request)
        .and_then(|plan| {
            let filters = components.compiler.asked_filters(&compile_request, &plan)?;
            Ok((plan, filters))
        });
    drop(stage);
    match compiled {
        Ok(compiled) => Ok(compiled),
        Err(CompileFailure::Rejected {
            diagnostics,
            warnings,
        }) => Err(Refusal {
            document: Box::new(failures::compilation(&diagnostics, request_id)),
            exact: None,
            warnings,
            model: None,
        }),
        Err(CompileFailure::Internal) => {
            Err(failures::code(ErrorCode::Internal, request_id).into())
        }
    }
}
