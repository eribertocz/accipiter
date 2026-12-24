//! What a data request asks: the question of a client, or the one the core writes for "values of
//! a field" (DIS-5.1). Everything after stage 4 is the same for both.

use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::ResultFormat;
use accipiter_contracts::documents::request::{Request, RequestForm};
use accipiter_contracts::failure::AccipiterError;
use accipiter_contracts::{RequestId, SessionTicket};
use accipiter_ports::{Identity, ValuesAsked, ValuesRefusal};
use serde_json::Map;

use super::description::describe;
use super::pinning::Pin;
use super::refusal::Refusal;
use super::{DataComponents, failures};

/// The question of a request, written again for each of its attempts (SES-7.5).
#[derive(Clone)]
pub(super) enum Question {
    /// The request of a client, compiled as it came (REC-6.1).
    Client(Arc<Request>),
    /// The values of a field, over the model each attempt pins.
    Values(Arc<FieldValues>),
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
    /// The request stage 4 reads: its ticket, time zone and reference time.
    pub(super) fn pinned_with(&self) -> &Request {
        match self {
            Self::Client(request) => request,
            Self::Values(values) => &values.unwritten,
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
            Self::Client(request) => return Ok(Arc::clone(request)),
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
