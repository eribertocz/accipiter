//! Stages 3 to 6 of a data request and its start record: limit, pin, compile, choose the
//! executor, then record the start before anything executes (REC-4, REC-5, REC-6, REC-11.2).

use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::ResultFormat;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::request::{Request, RequestForm};
use accipiter_ports::{
    ActiveModel, AdoptedPublication, AuditEvent, CompileFailure, CompileRequest, CompiledPlan,
    ConcurrencySlot, ExecutionLimits, Executor, Form, Identity, LimitedUser, RecordPosition,
    RequestContext, RequestOutcome, RequestStart, ResultFingerprinter,
};

use super::progress::Progress;
use super::records::{self, PinnedFacts};
use super::stream::ResultStream;
use super::{QueryPath, Received, Stage, delivery, failures};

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
    pub(super) context: RequestContext,
    pub(super) pinned: PinnedFacts,
    pub(super) publication: AdoptedPublication,
    pub(super) plan: CompiledPlan,
    pub(super) executor: Arc<dyn Executor>,
    pub(super) limits: ExecutionLimits,
    pub(super) start_record: RecordPosition,
    pub(super) format: ResultFormat,
}

/// A request refused before it started: its error and the warnings of the compiler.
struct Refusal {
    document: Box<ErrorDocument>,
    warnings: Vec<String>,
}

impl From<ErrorDocument> for Refusal {
    fn from(document: ErrorDocument) -> Self {
        Self {
            document: Box::new(document),
            warnings: Vec::new(),
        }
    }
}

/// A request pinned and compiled (stages 4 and 5).
struct Compiled {
    pinned: PinnedFacts,
    publication: AdoptedPublication,
    plan: CompiledPlan,
}

impl QueryPath {
    /// Runs `request` of the caller `identity`, already received and identified (stages 3 to
    /// 10 of REC-4), whose status is kept from the start (API-6.1). The SQL and the parameters of the plan go to the executor unchanged
    /// (REC-1.3); no field of the plan reaches the client (REC-6.5).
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
        let context = records::context(received, Some(identity));
        let mut progress = Progress::new(&self.components, received.request_id, identity);
        progress.running().await;
        match self.admit(received, identity, request, &context).await {
            Ok(started) => Ok(delivery::start(
                Arc::clone(&self.components),
                started,
                progress,
            )),
            Err(refusal) => {
                let status = records::error_status(&refusal.document);
                let event = records::rejection(received, context, status, refusal.warnings);
                self.record_quietly(&event).await;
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
        context: &RequestContext,
    ) -> Result<Started, Refusal> {
        let request_id = received.request_id;
        let user = LimitedUser::of(identity);
        let limits = &self.components.limits;
        let stage = self.time(received, Stage::Limit);
        limits
            .admit_rate(&user)
            .map_err(|rejection| failures::limit(rejection, request_id))?;
        let slot = limits
            .admit_concurrent(&user)
            .map_err(|rejection| failures::limit(rejection, request_id))?;
        drop(stage);
        let compiled = self.pin_and_compile(received, identity, request).await?;
        let facts = &compiled.plan.facts;
        let executor = self
            .components
            .executors
            .iter()
            .find(|executor| executor.serves(&facts.dialect, &facts.data_source))
            .cloned()
            .ok_or_else(|| failures::code(ErrorCode::RecNoExecutor, request_id))?;
        let fingerprinter = self
            .components
            .receipts
            .fingerprinter(&facts.result_schema)
            .map_err(|_| failures::schema_mismatch(request_id))?;
        let execution_limits = limits.execution_limits(&user, facts.limits);
        let start_record = self.record_start(context, request, &compiled).await?;
        Ok(Started {
            admitted: Admitted {
                received: received.clone(),
                context: context.clone(),
                pinned: compiled.pinned,
                publication: compiled.publication,
                plan: compiled.plan,
                executor,
                limits: execution_limits,
                start_record,
                format: request.result_format.unwrap_or(ResultFormat::Arrow),
            },
            fingerprinter,
            slot,
        })
    }

    /// Stage 4, then stage 5: the active model and the publication are taken once, here, and
    /// kept to the end (REC-5.2); the question goes to the compiler unchanged (REC-6.1).
    async fn pin_and_compile(
        &self,
        received: &Received,
        identity: &Identity,
        request: &Request,
    ) -> Result<Compiled, Refusal> {
        let request_id = received.request_id;
        let stage = self.time(received, Stage::Pin);
        let (model, publication, pinned) = self.pin(received, request).await?;
        drop(stage);
        let stage = self.time(received, Stage::Compile);
        let compiled = self.components.compiler.compile(&CompileRequest {
            model: &model,
            publication: &publication,
            question: &request.form,
            time_zone: &pinned.time_zone,
            reference_time: &pinned.reference_time,
            identity,
        });
        drop(stage);
        match compiled {
            Ok(plan) => Ok(Compiled {
                pinned,
                publication,
                plan,
            }),
            Err(CompileFailure::Rejected {
                diagnostics,
                warnings,
            }) => Err(Refusal {
                document: Box::new(failures::compilation(&diagnostics, request_id)),
                warnings,
            }),
            Err(CompileFailure::Internal) => {
                Err(failures::code(ErrorCode::Internal, request_id).into())
            }
        }
    }

    /// Stage 4: the active model and the publication offered now, the time zone and the
    /// reference time (REC-5.2, REC-5.3, REC-2.6, REC-2.7).
    async fn pin(
        &self,
        received: &Received,
        request: &Request,
    ) -> Result<(ActiveModel, AdoptedPublication, PinnedFacts), Refusal> {
        let request_id = received.request_id;
        let models = self
            .components
            .models
            .active_model()
            .await
            .map_err(|error| failures::code(error.code(), request_id))?;
        let model = models
            .require()
            .map_err(|code| failures::code(code, request_id))?
            .clone();
        let state = self.components.publication.current();
        let publication = state
            .require()
            .map_err(|code| failures::code(code, request_id))?
            .clone();
        let pinned = PinnedFacts {
            model: model.version().clone(),
            manifest_id: publication.manifest_id().clone(),
            time_zone: request.time_zone.as_ref().map_or_else(
                || self.components.business_time_zone.clone(),
                |zone| zone.as_str().to_owned(),
            ),
            reference_time: request.reference_time.as_ref().map_or_else(
                || received.received_at.rfc3339_microseconds(),
                |time| time.as_str().to_owned(),
            ),
        };
        Ok((model, publication, pinned))
    }

    /// The start record: the identity, the request and what was pinned, written before
    /// anything executes and before any data leaves (REC-11.2, REC-5.4, AUD-3.5).
    async fn record_start(
        &self,
        context: &RequestContext,
        request: &Request,
        compiled: &Compiled,
    ) -> Result<RecordPosition, Refusal> {
        let event = AuditEvent::RequestStart(RequestStart {
            context: context.clone(),
            pinned: Some(records::pinned(&compiled.pinned)),
            asked: Some(records::asked(&compiled.plan.facts, form_of(&request.form))),
            plan: Some(records::plan(&compiled.plan.facts)),
        });
        self.components
            .audit
            .record(&event)
            .await
            .map_err(|error| failures::code(error.code(), context.request_id).into())
    }
}

/// The form of the question, for the audit log.
const fn form_of(form: &RequestForm) -> Form {
    match form {
        RequestForm::Query(_) => Form::Query,
        RequestForm::Sql(_) => Form::Sql,
    }
}
