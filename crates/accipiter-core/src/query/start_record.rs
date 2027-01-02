//! The start record of a data request, written before anything executes (REC-11.2).

use accipiter_contracts::RequestId;
use accipiter_contracts::documents::request::{Request, RequestForm};
use accipiter_ports::{
    AskedFilter, AuditEvent, CompiledPlan, Form, Identity, RecordPosition, RequestContext,
    RequestStart, SealedContent, SecurityContext,
};

use super::records::{self, PinnedFacts};
use super::refusal::Refusal;
use super::{DataComponents, failures};

/// What the start record of a request is written from.
pub(super) struct Start<'a> {
    pub(super) context: &'a RequestContext,
    pub(super) identity: &'a Identity,
    pub(super) request: &'a Request,
    pub(super) pinned: &'a PinnedFacts,
    pub(super) plan: &'a CompiledPlan,
    pub(super) filters: &'a [AskedFilter],
    /// The job whose stored result the request collects, if it does.
    pub(super) collected: Option<RequestId>,
}

/// The start record: the identity, the session of the ticket if any, the request and what was
/// pinned, written before anything executes and before any data leaves (REC-11.2, REC-5.4,
/// SES-2.8, AUD-3.5). Its sealed part holds the request, without its ticket, and the security
/// context handed to the compiler (AUD-3.2).
pub(super) async fn record_start(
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
            start.collected,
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
