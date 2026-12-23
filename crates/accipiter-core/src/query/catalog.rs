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
    CatalogKey, CatalogPage, CatalogPageRequest, CatalogRefusal, Catalogs, CompileFailure,
    DescribeAnswer, DescribeFailure, DescribeRequest, DescribedModel, Identity, ModelDescriber,
    ModelDescription, ModelVersion, UserCatalog,
};
use serde_json::{Map, Value};

use super::discover::{DiscoverChecked, DiscoverPin, DiscoverReceived};
use super::{QueryPath, failures};

/// The components of the discover functions, and only of them.
pub struct DiscoverComponents {
    /// What one identity may ask of a model (DIS-1.1).
    pub describer: Arc<dyn ModelDescriber>,
    /// The catalogs made of it (DIS-2.5).
    pub catalogs: Arc<dyn Catalogs>,
}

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

pub(super) type Answered<T> = Result<T, Box<ErrorDocument>>;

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
    ) -> Answered<CatalogReply> {
        let request_id = received.request_id();
        let body = asked.as_ref().ok().and_then(|asked| asked.body.as_ref());
        let check = || match asked {
            Ok(asked) => Ok(DiscoverChecked {
                ticket: asked.ticket_read().cloned(),
                request: asked,
            }),
            Err(rejection) => Err(rejected(rejection, request_id)),
        };
        self.discover(received, identity, body, check, async |pin, asked| {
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
        let catalogs = &self.components.discover.catalogs;
        let key = CatalogKey {
            version: pin.active()?.version(),
            catalog: pin.adopted()?.catalog(),
            identity,
        };
        if let Some(kept) = catalogs.kept(&key) {
            return Ok(kept);
        }
        let model = DescribedModel::Read(pin.active()?);
        let description = self.described(model, pin, identity, request_id).await?;
        catalogs
            .keep(&key, &description)
            .ok_or_else(|| internal(request_id))
    }

    /// What `identity` may ask of the pinned `model`, which every function needs.
    async fn described(
        &self,
        model: DescribedModel<'_>,
        pin: &DiscoverPin,
        identity: &Identity,
        request_id: RequestId,
    ) -> Answered<ModelDescription> {
        match self.describe(model, pin, identity).await? {
            Ok(DescribeAnswer::Described(description)) => Ok(description),
            Ok(DescribeAnswer::Unreadable) => Err(internal(request_id)),
            Err(failure) => Err(described_failure(&failure, request_id)),
        }
    }

    /// The answer of the describer over the catalog schema of the pinned publication.
    async fn describe(
        &self,
        model: DescribedModel<'_>,
        pin: &DiscoverPin,
        identity: &Identity,
    ) -> Answered<Result<DescribeAnswer, DescribeFailure>> {
        let request = DescribeRequest {
            model,
            catalog: pin.adopted()?.catalog(),
            identity,
        };
        Ok(self.components.discover.describer.describe(request).await)
    }

    /// The news from the previous active model to the one of `pin`, both read against the same
    /// publication and for the same security context (DIS-8.3).
    async fn catalog_changes(
        &self,
        pin: &DiscoverPin,
        identity: &Identity,
        request_id: RequestId,
    ) -> Answered<ChangesAnswer> {
        let model = DescribedModel::Read(pin.active()?);
        let current = self.described(model, pin, identity, request_id).await?;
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
        match self
            .describe(DescribedModel::Stored(version), pin, identity)
            .await?
        {
            Ok(DescribeAnswer::Described(description)) => Ok(Some((version, description))),
            Ok(DescribeAnswer::Unreadable)
            | Err(DescribeFailure::Compiler(CompileFailure::Rejected { .. })) => Ok(None),
            Err(failure) => Err(described_failure(&failure, request_id)),
        }
    }
}

/// The document of a request whose form was rejected.
pub(super) fn rejected(rejection: &DiscoverRejection, request_id: RequestId) -> Box<ErrorDocument> {
    Box::new(failures::document(rejection.error(request_id), request_id))
}

pub(super) fn internal(request_id: RequestId) -> Box<ErrorDocument> {
    Box::new(failures::code(ErrorCode::Internal, request_id))
}

/// A context the compiler does not admit answers what a query gets (DIS-1.8).
fn described_failure(failure: &DescribeFailure, request_id: RequestId) -> Box<ErrorDocument> {
    Box::new(match failure {
        DescribeFailure::Compiler(CompileFailure::Rejected { diagnostics, .. }) => {
            failures::compilation(diagnostics, request_id)
        }
        DescribeFailure::Compiler(CompileFailure::Internal) => {
            failures::code(ErrorCode::Internal, request_id)
        }
        DescribeFailure::Registry(error) => failures::code(error.code(), request_id),
    })
}

pub(super) fn refused(refusal: CatalogRefusal, request_id: RequestId) -> Box<ErrorDocument> {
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
    Box::new(failures::document(error, request_id))
}

fn version_text(version: &ModelVersion, request_id: RequestId) -> Answered<NonEmptyText> {
    NonEmptyText::try_from(version.as_str().to_owned()).map_err(|_| internal(request_id))
}
