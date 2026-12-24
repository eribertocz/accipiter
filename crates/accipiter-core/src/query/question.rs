//! What a data request asks: the question of a client, the one the core writes for "values of a
//! field" (DIS-5.1), or a list of the search by value (DIS-9.4a). Everything after stage 4 is the
//! same for all.

use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::ResultFormat;
use accipiter_contracts::documents::request::{Request, RequestForm};
use accipiter_contracts::failure::AccipiterError;
use accipiter_contracts::{RequestId, SessionTicket};
use accipiter_ports::{Identity, RequestContext, ValuesAsked, ValuesRefusal};
use serde_json::Map;

use super::description::describe;
use super::pinning::{self, Pin};
use super::refusal::Refusal;
use super::{DataComponents, Received, failures};

/// The question of a request, written again for each of its attempts (SES-7.5).
#[derive(Clone)]
pub(super) enum Question {
    /// The request of a client, compiled as it came (REC-6.1).
    Client(Arc<Request>),
    /// The values of a field, over the model each attempt pins.
    Values(Arc<FieldValues>),
    /// A list of values of a search by value, over what the search pinned (DIS-9.4a).
    List(Arc<ValueList>),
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
            Self::Client(request) => request,
            Self::Values(values) => &values.unwritten,
            Self::List(list) => {
                context.session_id.clone_from(&list.pin.facts.session_id);
                return Ok(list.pin.clone());
            }
        };
        pinning::pin(components, identity, request, received, context).await
    }

    /// Whether it may be asked again over a more recent state (SES-7.5): a list may not, because
    /// all those of a search are over the same one (DIS-9.4a).
    pub(super) const fn follows_the_current_state(&self) -> bool {
        !matches!(self, Self::List(_))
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
            Self::Client(request) => return Ok(Arc::clone(request)),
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
