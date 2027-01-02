//! What a data request asks: the question of a client, the one the core writes for "values of a
//! field" (DIS-5.1), or a list of the search by value (DIS-9.4a). Everything after stage 4 is the
//! same for all.

use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::ResultFormat;
use accipiter_contracts::documents::request::{Request, RequestForm};
use accipiter_contracts::failure::AccipiterError;
use accipiter_contracts::{RequestId, SessionTicket};
use accipiter_ports::{
    Identity, PlanFacts, RequestContext, StoredResult, ValuesAsked, ValuesRefusal,
};
use serde_json::Map;

use super::compiling::Compiled;
use super::description::describe;
use super::idempotency::{Entry, Joined};
use super::pinning::{self, Pin};
use super::refusal::Refusal;
use super::{DataComponents, Received, failures};

/// The question of a request, written again for each of its attempts (SES-7.5).
#[derive(Clone)]
pub(super) enum Question {
    /// The request of a client, compiled as it came (REC-6.1).
    Client(Arc<Request>),
    /// That of a client which is the first with its idempotency key: those of this replica that
    /// come after share its execution (REC-10.3a).
    First(Arc<Request>, Arc<Entry>),
    /// That of a client which came with the key of a request that runs, over what that one pinned.
    Joined(Arc<Request>, Box<Joined>),
    /// That of a job, over what it pinned when it was created (JOB-1.2).
    Pinned(Arc<Request>, Arc<Pin>),
    /// That of a job whose stored result is collected (JOB-3.2).
    Stored(Arc<Request>, Arc<Pin>, Arc<CollectedJob>),
    /// The values of a field, over the model each attempt pins.
    Values(Arc<FieldValues>),
    /// A list of values of a search by value, over what the search pinned (DIS-9.4a).
    List(Arc<ValueList>),
}

/// The stored result that a request collects.
pub(super) struct CollectedJob {
    /// Its job.
    pub(super) job_id: RequestId,
    /// The result.
    pub(super) result: StoredResult,
}

/// A list of values, as a search by value reads it.
pub(super) struct ValueList {
    request: Arc<Request>,
    pin: Pin,
}

impl ValueList {
    /// The list that the question `form` asks for, over `pin`. It takes the format whose rows
    /// only the limits bound: the maximum of the `json` format is not for it (DIS-9.4a).
    pub(super) fn new(form: RequestForm, pin: Pin) -> Self {
        let request = Arc::new(Request {
            result_format: Some(ResultFormat::Arrow),
            ..Request::asking(form)
        });
        Self { request, pin }
    }
}

/// "Values of a field", as asked.
pub(super) struct FieldValues {
    asked: ValuesAsked,
    /// The request without its question, which needs the pinned model.
    unwritten: Request,
}

impl FieldValues {
    /// The values `asked`, with the session `ticket`.
    pub(super) fn new(asked: ValuesAsked, ticket: Option<SessionTicket>) -> Self {
        let unwritten = Request {
            session: ticket,
            result_format: Some(ResultFormat::Json),
            ..Request::asking(RequestForm::Query(Map::new()))
        };
        Self { asked, unwritten }
    }
}

impl Question {
    /// Stage 4: what the question is asked over. Once the ticket passes its checks, `context`
    /// carries its session (SES-2.8).
    ///
    /// # Errors
    ///
    /// The refusal of [`pinning::pin`].
    pub(super) async fn pin(
        &self,
        components: &DataComponents,
        identity: &Identity,
        received: &Received,
        context: &mut RequestContext,
    ) -> Result<Pin, Refusal> {
        let request = match self {
            Self::Client(request) | Self::First(request, _) => request,
            Self::Values(values) => &values.unwritten,
            Self::Joined(_, joined) => return Ok(already_pinned(&joined.pin, context)),
            Self::Pinned(_, pin) | Self::Stored(_, pin, _) => {
                return Ok(already_pinned(pin, context));
            }
            Self::List(list) => return Ok(already_pinned(&list.pin, context)),
        };
        let pin = pinning::pin(components, identity, request, received, context).await?;
        if let Self::First(_, entry) = self {
            entry.pinned(pin.clone());
        }
        Ok(pin)
    }

    /// Whether it may be asked again over a more recent state (SES-7.5): a list may not, because
    /// all those of a search are over the same one (DIS-9.4a), nor a job, which keeps what it
    /// pinned (JOB-1.2).
    pub(super) const fn follows_the_current_state(&self) -> bool {
        !matches!(self, Self::List(_) | Self::Pinned(..) | Self::Stored(..))
    }

    /// The question of the retry, over the state that is current then (SES-7.5).
    pub(super) fn again(&self) -> Self {
        match self {
            Self::First(request, _) | Self::Joined(request, _) => Self::Client(Arc::clone(request)),
            question => question.clone(),
        }
    }

    /// The request of a client that waits for its result.
    pub(super) fn asked(&self) -> Option<&Request> {
        match self {
            Self::Client(request) | Self::First(request, _) | Self::Joined(request, _) => {
                Some(request)
            }
            Self::Pinned(..) | Self::Stored(..) | Self::Values(_) | Self::List(_) => None,
        }
    }

    /// The first request with the same idempotency key, when it is another.
    pub(super) fn joined(&self) -> Option<&Joined> {
        match self {
            Self::Joined(_, joined) => Some(joined),
            _ => None,
        }
    }

    /// What the execution of the requests with its idempotency key is found by, if it has one.
    pub(super) fn shared_as(&self) -> Option<&str> {
        match self {
            Self::First(_, entry) => Some(entry.shared_as()),
            Self::Joined(_, joined) => Some(joined.entry.shared_as()),
            _ => None,
        }
    }

    /// The stored result that it collects, if it does.
    pub(super) fn collected(&self) -> Option<&Arc<CollectedJob>> {
        match self {
            Self::Stored(_, _, collected) => Some(collected),
            _ => None,
        }
    }

    /// What `compiled` gives for it: a collection whose permissions no longer compile the request
    /// of the job, or compile another plan, is refused (JOB-3.2).
    ///
    /// # Errors
    ///
    /// That refusal, and the one of `compiled`.
    pub(super) fn checked(
        &self,
        compiled: Result<Compiled, Refusal>,
        request_id: RequestId,
    ) -> Result<Compiled, Refusal> {
        let Some(collected) = self.collected() else {
            return compiled;
        };
        let same = |facts: &PlanFacts| facts.cache_key == collected.result.cache_key;
        match compiled {
            Ok(compiled) if same(&compiled.plan.facts) => Ok(compiled),
            Err(refusal) if refusal.document.diagnostics.is_none() => Err(refusal),
            _ => Err(failures::code(ErrorCode::JobPermissionsChanged, request_id).into()),
        }
    }

    /// The request that is compiled and recorded, over `pinned`.
    ///
    /// # Errors
    ///
    /// For the values of a field, before it is compiled: `ACC_DIS_NOT_FOUND` for a field that is
    /// not in the catalog of `identity` (DIS-5.3a), and `ACC_DIS_REQUEST_INVALID` on `/contains`
    /// for one that is not a text (DIS-5.3b); or the failure of the description.
    pub(super) async fn request(
        &self,
        components: &DataComponents,
        identity: &Identity,
        pinned: &Pin,
        request_id: RequestId,
    ) -> Result<Arc<Request>, Refusal> {
        let values = match self {
            Self::Client(request)
            | Self::First(request, _)
            | Self::Joined(request, _)
            | Self::Pinned(request, _)
            | Self::Stored(request, _, _) => return Ok(Arc::clone(request)),
            Self::List(list) => return Ok(Arc::clone(&list.request)),
            Self::Values(values) => values,
        };
        let catalog = pinned.publication.catalog();
        let description =
            describe(components, identity, &pinned.model, catalog, request_id).await?;
        let form = components
            .discover
            .values
            .question(description.document.bytes(), &values.asked)
            .map_err(|refusal| refused(refusal, request_id))?;
        Ok(Arc::new(Request {
            form,
            ..values.unwritten.clone()
        }))
    }
}

/// `pin`, which was read before the request: `context` carries its session.
fn already_pinned(pin: &Pin, context: &mut RequestContext) -> Pin {
    context.session_id.clone_from(&pin.facts.session_id);
    pin.clone()
}

/// The error of a question that was not written.
fn refused(refusal: ValuesRefusal, request_id: RequestId) -> Refusal {
    match refusal {
        ValuesRefusal::NotFound => failures::code(ErrorCode::DisNotFound, request_id).into(),
        ValuesRefusal::ContainsNotText => {
            let error = AccipiterError::new(ErrorCode::DisRequestInvalid, request_id)
                .with_location("/contains".to_owned());
            failures::document(error, request_id).into()
        }
        ValuesRefusal::Unreadable => failures::code(ErrorCode::Internal, request_id).into(),
    }
}
