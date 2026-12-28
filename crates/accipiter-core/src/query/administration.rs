//! The administration of the model registry: who may call it, its records and the action
//! itself (ADM-1.1, ADM-1.2, ADM-3, AUD-2.2, AUD-3.5).
//!
//! A door hands the core an [`AdminReceived`] for each request to an administration route,
//! before authentication. Every rejection, at any stage, is the one `admin` end record of the
//! request with its exact code (AUD-2.2). An action that passes the checks of the door and of
//! stage 2 has a start record, confirmed by the store before the registry is called, and an end
//! record with its outcome (ADM-1.2, AUD-3.5): with the audit log down, nothing is applied and
//! the answer is `ACC_AUD_UNAVAILABLE` (AUD-1.2).

use std::borrow::Cow;
use std::net::IpAddr;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::error::{Diagnostic, ErrorDocument};
use accipiter_contracts::{NonEmptyText, RequestId};
use accipiter_ports::{
    AdminAction, Administrator, AuditEvent, Identity, ModelEntry, ModelRegistryError, ModelVersion,
    RecordPosition, RecordedIdentity, Registration, Scope, ScopeInsufficient, Status,
};
use serde_json::Map;

use super::{QueryPath, failures};
use crate::{AuthenticationFailure, PresentedToken};

/// A request to an administration route, as a door received it (AUD-2.2, AUD-3.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminReceived {
    /// The identifier of the request (REC-3.1).
    pub request_id: RequestId,
    /// The action: the `operationId` of the route.
    pub action: &'static str,
    /// The value of the path parameter of the route, absent for a route without one.
    pub target: Option<String>,
}

/// What an administration request of the model registry asks (ADM-3). The version of
/// `propose`, `approve` and `activate` is the target of the [`AdminReceived`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelOperation {
    /// See the models (ADM-3.3).
    List,
    /// Register the model document `model`, with the informative `label` (ADM-3.1, ADM-3.2).
    Register {
        /// The model document, as the request body carried it.
        model: String,
        /// The informative label.
        label: Option<String>,
    },
    /// Propose the version for activation (ADM-3.4).
    Propose,
    /// Approve the proposal of the version (ADM-3.4).
    Approve,
    /// Activate the version (ADM-3.4, ADM-3.5).
    Activate,
}

/// The answer of an administration action of the model registry (ADM-3.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdminAnswer {
    /// The registered versions, newest registration first.
    Models(Vec<ModelEntry>),
    /// The version was registered now (201).
    Created(ModelEntry),
    /// The entry of the version (200): already registered, proposed, approved or activated.
    Entry(ModelEntry),
}

impl QueryPath {
    /// Authenticates the caller of the administration request `received` (stage 2). A
    /// rejection is its one `admin` end record, with its exact code and without the token
    /// (AUD-2.2, IDN-11.8).
    ///
    /// # Errors
    ///
    /// [`AuthenticationFailure`] with what the client may see (IDN-11.4).
    pub async fn identify_admin(
        &self,
        received: &AdminReceived,
        origin: IpAddr,
        presented: PresentedToken,
    ) -> Result<Identity, AuthenticationFailure> {
        match self
            .identity
            .authenticate_exactly(Door::Api, &received.request_id, origin, presented)
            .await
        {
            Ok(authenticated) => Ok(self.accepted(authenticated).await),
            Err(refused) => {
                self.record_braked(origin, &refused).await;
                self.record_admin_end(received, None, Cow::Borrowed(refused.code))
                    .await;
                Err(refused.failure)
            }
        }
    }

    /// Checks the scopes of the administration route, `accipiter:admin` (ADM-1.1, IDN-6.6). A
    /// rejection is recorded like any other (AUD-2.2).
    ///
    /// # Errors
    ///
    /// [`ScopeInsufficient`] naming the first missing scope.
    pub async fn require_admin_scopes(
        &self,
        received: &AdminReceived,
        identity: &Identity,
        scopes: &[Scope],
    ) -> Result<(), ScopeInsufficient> {
        let checked = self
            .identity
            .require_scopes(&received.request_id, identity, scopes);
        if let Err(refused) = checked {
            self.record_admin_end(received, Some(identity), Cow::Borrowed(refused.code()))
                .await;
        }
        checked
    }

    /// Records the rejection of `received` with `code`, for a check the door makes itself, such
    /// as the media type or the form of the body (AUD-2.2).
    pub async fn record_admin_rejected(
        &self,
        received: &AdminReceived,
        identity: Option<&Identity>,
        code: ErrorCode,
    ) {
        self.record_admin_end(received, identity, Cow::Borrowed(code.text()))
            .await;
    }

    /// Applies `operation` of `received` for `identity`, who holds `accipiter:admin`: its start
    /// record first, confirmed by the store, then the registry, then its end record with the
    /// outcome (ADM-1.2, AUD-3.5).
    ///
    /// # Errors
    ///
    /// `ACC_AUD_UNAVAILABLE` when the start record is not confirmed, and then nothing is
    /// applied (AUD-1.2); otherwise the code of the registry (ADM-3).
    pub async fn administer(
        &self,
        received: &AdminReceived,
        identity: &Identity,
        operation: ModelOperation,
    ) -> Result<AdminAnswer, Box<ErrorDocument>> {
        let action = admin_action(received, Some(identity));
        self.start_action(received, &action).await?;
        let outcome = self.apply(received, identity, operation).await;
        let status = match &outcome {
            Ok(_) => Status::Ok,
            Err(error) => error_status(error.code()),
        };
        self.end_action(action, status).await;
        outcome.map_err(|error| Box::new(registry_document(&error, received.request_id)))
    }

    /// Records that `action` of `received` starts, before it is applied (ADM-1.2), and answers where
    /// the record is in the chain of this replica.
    ///
    /// # Errors
    ///
    /// `ACC_AUD_UNAVAILABLE` when the store does not confirm the record: the action must not be
    /// applied (AUD-1.2).
    pub(super) async fn start_action(
        &self,
        received: &AdminReceived,
        action: &AdminAction,
    ) -> Result<RecordPosition, Box<ErrorDocument>> {
        let start = AuditEvent::AdminStart(action.clone());
        let error = match self.components.audit.record(&start).await {
            Ok(position) => return Ok(position),
            Err(error) => error,
        };
        let status = error_status(error.code());
        self.end_action(action.clone(), status).await;
        Err(Box::new(failures::code(error.code(), received.request_id)))
    }

    /// Records the end of `action` with its outcome `status` (AUD-3.5).
    pub(super) async fn end_action(&self, action: AdminAction, status: Status) {
        self.record_quietly(&AuditEvent::AdminEnd { action, status })
            .await;
    }

    /// Calls the registry for `operation`, as the administrator `identity`.
    async fn apply(
        &self,
        received: &AdminReceived,
        identity: &Identity,
        operation: ModelOperation,
    ) -> Result<AdminAnswer, ModelRegistryError> {
        let by = Administrator::from(identity);
        let registry = self.components.registry.as_ref();
        match operation {
            ModelOperation::List => registry.list_models(&by).await.map(AdminAnswer::Models),
            ModelOperation::Register { model, label } => {
                let publication = self.components.publication.current();
                let registration = registry
                    .register_model(model.into_bytes(), label, &publication, &by)
                    .await?;
                Ok(match registration {
                    Registration::Created(entry) => AdminAnswer::Created(entry),
                    Registration::AlreadyRegistered(entry) => AdminAnswer::Entry(entry),
                })
            }
            ModelOperation::Propose => {
                let version = version(received)?;
                let entry = registry.propose_model(&version, &by).await?;
                Ok(AdminAnswer::Entry(entry))
            }
            ModelOperation::Approve => {
                let version = version(received)?;
                let entry = registry.approve_model(&version, &by).await?;
                Ok(AdminAnswer::Entry(entry))
            }
            ModelOperation::Activate => {
                let version = version(received)?;
                let publication = self.components.publication.current();
                let entry = registry.activate_model(&version, &publication, &by).await?;
                Ok(AdminAnswer::Entry(entry))
            }
        }
    }

    /// Records the one end record of a rejected administration request (AUD-2.2).
    async fn record_admin_end(
        &self,
        received: &AdminReceived,
        identity: Option<&Identity>,
        code: Cow<'static, str>,
    ) {
        let action = admin_action(received, identity);
        self.end_action(action, Status::Error { code }).await;
    }
}

/// What every record of the administration request `received` carries (AUD-3.5).
pub(super) fn admin_action(received: &AdminReceived, identity: Option<&Identity>) -> AdminAction {
    AdminAction {
        request_id: Some(received.request_id),
        identity: identity.map(RecordedIdentity::from),
        action: received.action.to_owned(),
        target: received.target.clone(),
        purge: None,
    }
}

/// The error document of a failure of the registry: its code, with the diagnostics of Menura
/// of an invalid or incompatible model, in their order (ADM-3.1, ADM-3.4).
fn registry_document(error: &ModelRegistryError, request_id: RequestId) -> ErrorDocument {
    let mut document = failures::code(error.code(), request_id);
    let diagnostics: Option<Vec<Diagnostic>> = error
        .diagnostics()
        .iter()
        .map(|diagnostic| {
            Some(Diagnostic {
                code: NonEmptyText::try_from(diagnostic.code.clone()).ok()?,
                message: NonEmptyText::try_from(diagnostic.message.clone()).ok()?,
                location: None,
                additional: Map::new(),
            })
        })
        .collect();
    match diagnostics {
        Some(diagnostics) if !diagnostics.is_empty() => document.diagnostics = Some(diagnostics),
        Some(_) => {}
        None => document = failures::code(ErrorCode::Internal, request_id),
    }
    document
}

/// The status of a failure with `code`.
pub(super) fn error_status(code: ErrorCode) -> Status {
    Status::Error {
        code: Cow::Borrowed(code.text()),
    }
}

/// The version the target of `received` names. A target that is not a `model_hash` names no
/// registered version (ADM-3.2).
fn version(received: &AdminReceived) -> Result<ModelVersion, ModelRegistryError> {
    received
        .target
        .as_deref()
        .and_then(ModelVersion::new)
        .ok_or(ModelRegistryError::NotFound)
}
