//! The functions over the catalog of a user: the catalog itself, one element, what can be
//! combined and the news of the model (DIS-2, DIS-3, DIS-8.2).
//!
//! Each is only the work of a discover function, which [`QueryPath::discover`] runs after the
//! limits and the pin and records. The catalog comes from the description of the pinned model
//! for the security context of the request (DIS-1.1): kept, or described now. Everything a user
//! names is looked up in that catalog and nowhere else (DIS-1.3a).

use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::discover::{
    ChangesAnswer, CombinableAnswer, CombinableBody, DiscoverRejection, ElementAnswer, ElementBody,
};
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::failure::AccipiterError;
use accipiter_contracts::{NonEmptyText, Nullable, RequestId, SessionTicket};
use accipiter_ports::{
    CatalogKey, CatalogPage, CatalogPageRequest, CatalogRefusal, CompileFailure, DescribeAnswer,
    DescribeFailure, DescribeRequest, DescribedModel, Identity, ModelDescription, ModelVersion,
    UserCatalog,
};
use serde_json::{Map, Value};

use super::description::{describe, description_failure};
use super::discover::{DiscoverChecked, DiscoverReceived};
use super::discover_pin::DiscoverPin;
use super::refusal::Refusal;
use super::{QueryPath, failures};

/// A function over the catalog of a user, with what its request asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogOperation {
    /// One page of the catalog (DIS-2.4a).
    Page(CatalogPageRequest),
    /// One element (DIS-3.1a).
    Element(ElementBody),
    /// What can be combined with some metrics (DIS-3.2a).
    Combinable(CombinableBody),
    /// The news of the model (DIS-8.3a), which compares the active model whatever session the
    /// request carries.
    Changes,
}

/// What a request to a function over the catalog asks.
#[derive(Clone)]
pub struct CatalogAsked<O = CatalogOperation> {
    /// The function, or the body of a function with an answer of its own.
    pub operation: O,
    /// The session ticket, if it presents one (DIS-2.6). The news do not read it.
    pub ticket: Option<SessionTicket>,
    /// The languages of the user, as the text of `Accept-Language` (DIS-10.2).
    pub languages: Option<String>,
    /// The members of the body, if the function has one, for the sealed part of the record
    /// (AUD-3.2).
    pub body: Option<Map<String, Value>>,
}

impl CatalogAsked {
    /// The ticket the function reads: none for the news (DIS-8.3a).
    fn ticket_read(&self) -> Option<&SessionTicket> {
        match self.operation {
            CatalogOperation::Changes => None,
            _ => self.ticket.as_ref(),
        }
    }
}

/// The answer of a function over the catalog.
#[derive(Debug, Clone, PartialEq)]
pub enum CatalogReply {
    /// One page, or no changes (DIS-2.3).
    Page(CatalogPage),
    /// One element.
    Element(Box<ElementAnswer>),
    /// What can be combined.
    Combinable(Box<CombinableAnswer>),
    /// The news of the model.
    Changes(ChangesAnswer),
}

/// What a step of the work gives: its refusal may carry the warnings of the compiler.
pub(super) type Answered<T> = Result<T, Refusal>;

impl QueryPath {
    /// Answers `received` of `identity` with the function over the catalog that `asked` names.
    /// A request whose form the door rejected gives that rejection, which answers after the
    /// limits and before anything is read (DIS-3.1c).
    ///
    /// # Errors
    ///
    /// The document of the first check that fails, in the order of DIS-3.1c, recorded with its
    /// exact code; `ACC_AUD_UNAVAILABLE` when the store does not confirm the record of an answer
    /// (DIS-1.7a).
    pub async fn catalog(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        asked: &Result<CatalogAsked, DiscoverRejection>,
    ) -> Result<CatalogReply, Box<ErrorDocument>> {
        let request_id = received.request_id();
        let body = asked.as_ref().ok().and_then(|asked| asked.body.as_ref());
        let check = || match asked {
            Ok(asked) => Ok(DiscoverChecked {
                ticket: asked.ticket_read().cloned(),
                request: asked,
            }),
            Err(rejection) => Err(rejected(rejection, request_id)),
        };
        self.discover_or_refuse(received, identity, body, check, async |pin, asked| {
            self.catalog_reply(&pin, identity, asked, request_id).await
        })
        .await
    }

    async fn catalog_reply(
        &self,
        pin: &DiscoverPin,
        identity: &Identity,
        asked: &CatalogAsked,
        request_id: RequestId,
    ) -> Answered<CatalogReply> {
        let languages = asked.languages.as_deref();
        let catalog = self.user_catalog(pin, identity, request_id);
        let reply = match &asked.operation {
            CatalogOperation::Page(page) => {
                let answer = catalog.await?.page(languages, page);
                answer.map(CatalogReply::Page)
            }
            CatalogOperation::Element(body) => {
                let answer = catalog.await?.element(languages, body);
                answer.map(|answer| CatalogReply::Element(Box::new(answer)))
            }
            CatalogOperation::Combinable(body) => {
                let answer = catalog.await?.combinable(languages, body);
                answer.map(|answer| CatalogReply::Combinable(Box::new(answer)))
            }
            CatalogOperation::Changes => {
                let changes = self.catalog_changes(pin, identity, request_id).await?;
                Ok(CatalogReply::Changes(changes))
            }
        };
        reply.map_err(|refusal| refused(refusal, request_id))
    }

    /// The catalog of `identity` in what `pin` holds, kept or described now (DIS-2.5).
    pub(super) async fn user_catalog(
        &self,
        pin: &DiscoverPin,
        identity: &Identity,
        request_id: RequestId,
    ) -> Answered<Arc<dyn UserCatalog>> {
        let model = pin.active()?;
        let documents = pin.adopted()?.catalog();
        let key = CatalogKey {
            version: model.version(),
            catalog: documents,
            identity,
        };
        let request = DescribeRequest {
            model: DescribedModel::Read(model),
            catalog: documents,
            identity,
        };
        let discover = &self.components.discover;
        let describe = Box::pin(async move { discover.describer.describe(request).await });
        match discover.catalogs.catalog(key, describe).await {
            Ok(catalog) => catalog.ok_or_else(|| internal(request_id)),
            Err(failure) => Err(description_failure(failure, request_id)),
        }
    }

    /// What `identity` may ask of the model of `pin`, over its publication, which the news need.
    async fn described(
        &self,
        pin: &DiscoverPin,
        identity: &Identity,
        request_id: RequestId,
    ) -> Answered<ModelDescription> {
        let (model, catalog) = (pin.active()?, pin.adopted()?.catalog());
        describe(&self.components, identity, model, catalog, request_id).await
    }

    /// The news from the previous active model to the one of `pin`, both read against the same
    /// publication and for the same security context (DIS-8.3).
    async fn catalog_changes(
        &self,
        pin: &DiscoverPin,
        identity: &Identity,
        request_id: RequestId,
    ) -> Answered<ChangesAnswer> {
        let current = self.described(pin, identity, request_id).await?;
        let model = version_text(pin.active()?.version(), request_id)?;
        let Some((version, previous)) = self.previous(pin, identity, request_id).await? else {
            return Ok(ChangesAnswer {
                model,
                previous_model: Nullable::Null,
                changes: Vec::new(),
            });
        };
        let catalogs = &self.components.discover.catalogs;
        let changes = catalogs.changes(&previous, &current);
        Ok(ChangesAnswer {
            model,
            previous_model: Nullable::Value(version_text(version, request_id)?),
            changes: changes.ok_or_else(|| internal(request_id))?,
        })
    }

    /// The version active immediately before the model of `pin`, with its description; `None`
    /// when there is none, or it cannot be read by this version or with this security context
    /// (DIS-8.3b).
    async fn previous<'a>(
        &self,
        pin: &'a DiscoverPin,
        identity: &Identity,
        request_id: RequestId,
    ) -> Answered<Option<(&'a ModelVersion, ModelDescription)>> {
        let Some(version) = pin.active()?.previous() else {
            return Ok(None);
        };
        let request = DescribeRequest {
            model: DescribedModel::Stored(version),
            catalog: pin.adopted()?.catalog(),
            identity,
        };
        match self.components.discover.describer.describe(request).await {
            Ok(DescribeAnswer::Described(description)) => Ok(Some((version, description))),
            Ok(DescribeAnswer::Unreadable)
            | Err(DescribeFailure::Compiler(CompileFailure::Rejected { .. })) => Ok(None),
            Err(failure) => Err(description_failure(failure, request_id)),
        }
    }
}

/// The document of a request whose form was rejected.
pub(super) fn rejected(rejection: &DiscoverRejection, request_id: RequestId) -> Box<ErrorDocument> {
    Box::new(failures::document(rejection.error(request_id), request_id))
}

pub(super) fn internal(request_id: RequestId) -> Refusal {
    failures::code(ErrorCode::Internal, request_id).into()
}

pub(super) fn refused(refusal: CatalogRefusal, request_id: RequestId) -> Refusal {
    let error = match refusal {
        CatalogRefusal::CursorInvalid => {
            AccipiterError::new(ErrorCode::DisCursorInvalid, request_id)
        }
        CatalogRefusal::NotFound { location } => {
            let error = AccipiterError::new(ErrorCode::DisNotFound, request_id);
            match location {
                Some(location) => error.with_location(location),
                None => error,
            }
        }
    };
    failures::document(error, request_id).into()
}

fn version_text(version: &ModelVersion, request_id: RequestId) -> Answered<NonEmptyText> {
    NonEmptyText::try_from(version.as_str().to_owned()).map_err(|_| internal(request_id))
}
