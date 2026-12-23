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
use accipiter_contracts::documents::request::{Request, RequestForm};
use accipiter_ports::{
    AdoptedPublication, AskedFilter, AuditEvent, CompileFailure, CompileRequest, CompiledPlan,
    ConcurrencySlot, ExecutionLimits, Executor, Form, Identity, LimitedUser, RecordPosition,
    RequestContext, RequestOutcome, RequestStart, ResultFingerprinter, SealedContent,
    SecurityContext, Status,
};

use super::pinning::{Pin, pin};
use super::progress::Progress;
use super::records::{self, PinnedFacts};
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
    pub(super) request: Arc<Request>,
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

/// A request refused before it started: its error, the exact code of its end record when it
/// differs from the code of the error (SES-2.6), and the warnings of the compiler.
pub(super) struct Refusal {
    pub(super) document: Box<ErrorDocument>,
    pub(super) exact: Option<&'static str>,
    pub(super) warnings: Vec<String>,
}

impl Refusal {
    /// The refusal with the code `code`, whose end record carries `exact`.
    pub(super) fn exactly(code: ErrorCode, exact: &'static str, request_id: RequestId) -> Self {
        Self {
            document: Box::new(failures::code(code, request_id)),
            exact: (exact != code.text()).then_some(exact),
            warnings: Vec::new(),
        }
    }

    /// The end record of the refused request `received`, with `context`.
    pub(super) fn record(&self, received: &Received, context: RequestContext) -> AuditEvent {
        records::rejection(received, context, self.status(), self.warnings.clone())
    }

    /// The status of the end record: the exact code (SES-2.6, REC-11.3).
    pub(super) fn status(&self) -> Status {
        match self.exact {
            Some(exact) => Status::Error {
                code: std::borrow::Cow::Borrowed(exact),
            },
            None => records::error_status(&self.document),
        }
    }
}

impl From<ErrorDocument> for Refusal {
    fn from(document: ErrorDocument) -> Self {
        Box::new(document).into()
    }
}

impl From<Box<ErrorDocument>> for Refusal {
    fn from(document: Box<ErrorDocument>) -> Self {
        Self {
            document,
            exact: None,
            warnings: Vec::new(),
        }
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
        let mut context = records::context(received, Some(identity));
        let mut progress = Progress::new(&self.components, received.request_id, identity);
        progress.running().await;
        match self.admit(received, identity, request, &mut context).await {
            Ok(started) => Ok(delivery::start(
                Arc::clone(&self.components),
                started,
                progress,
                self.deliveries.begin(),
            )),
            Err(refusal) => {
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
                Err(refusal.document)
            }
        }
    }

    async fn admit(
        &self,
        received: &Received,
        identity: &Identity,
        request: &Request,
        context: &mut RequestContext,
    ) -> Result<Started, Refusal> {
        let slot = self.limit(received, identity)?;
        let request = Arc::new(request.clone());
        let (admitted, fingerprinter) = prepare(
            &self.components,
            received,
            identity,
            &request,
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

/// Stages 4 to 6 of `request` and its start record: pin, compile, choose the executor and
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
    request: &Arc<Request>,
    context: &mut RequestContext,
    attempt: Attempt,
) -> Result<(Admitted, Box<dyn ResultFingerprinter>), Refusal> {
    let request_id = received.request_id;
    let stage = received.timings.start(Stage::Pin, &components.clock);
    let pinned = pin(components, identity, request, received, context).await?;
    drop(stage);
    let (plan, filters) = compile(components, received, identity, request, &pinned)?;
    let facts = &plan.facts;
    let executor = components
        .executors
        .iter()
        .find(|executor| executor.serves(&facts.dialect, &facts.data_source))
        .cloned()
        .ok_or_else(|| failures::code(ErrorCode::RecNoExecutor, request_id))?;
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
    let retriable = attempt == Attempt::First && pinned.facts.session_id.is_none();
    let admitted = Admitted {
        received: received.clone(),
        identity: identity.clone(),
        request: Arc::clone(request),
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

/// Stage 5: the question goes to the compiler unchanged, with what stage 4 pinned (REC-6.1);
/// the compiler also gives the members of `asked.filters` of the plan (AUD-4.11).
fn compile(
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
        }),
        Err(CompileFailure::Internal) => {
            Err(failures::code(ErrorCode::Internal, request_id).into())
        }
    }
}

/// What the start record of a request is written from.
struct Start<'a> {
    context: &'a RequestContext,
    identity: &'a Identity,
    request: &'a Request,
    pinned: &'a PinnedFacts,
    plan: &'a CompiledPlan,
    filters: &'a [AskedFilter],
}

/// The start record: the identity, the session of the ticket if any, the request and what was
/// pinned, written before anything executes and before any data leaves (REC-11.2, REC-5.4,
/// SES-2.8, AUD-3.5). Its sealed part holds the request, without its ticket, and the security
/// context handed to the compiler (AUD-3.2).
async fn record_start(
    components: &DataComponents,
    start: &Start<'_>,
) -> Result<RecordPosition, Refusal> {
    let request_id = start.context.request_id;
    let sealed = SealedContent::new(start.request, SecurityContext::of(start.identity))
        .map_err(|error| Refusal::from(failures::code(error.code(), request_id)))?;
    let event = AuditEvent::RequestStart(Box::new(RequestStart {
        context: start.context.clone(),
        pinned: Some(records::pinned(start.pinned)),
        asked: Some(records::asked(
            &start.plan.facts,
            start.filters,
            form_of(&start.request.form),
        )),
        plan: Some(records::plan(&start.plan.facts)),
        sealed: Some(sealed),
    }));
    components
        .audit
        .record(&event)
        .await
        .map_err(|error| failures::code(error.code(), request_id).into())
}

/// The form of the question, for the audit log.
const fn form_of(form: &RequestForm) -> Form {
    match form {
        RequestForm::Query(_) => Form::Query,
        RequestForm::Sql(_) => Form::Sql,
    }
}
