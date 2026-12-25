//! The functions of the session routes (SES-3 to SES-5, SES-7.1, SES-7.2): opening a session,
//! now or in the past, describing it, its news, renewing it and closing it; and the pin of a
//! query that presents a ticket (REC-5.1, SES-7.4); behind the port [`Sessions`] that the core
//! calls.
//!
//! The ticket is checked by [`SessionTickets`]; the publication is the one offered
//! ([`Publications`]) or one of the list of adoptions (SES-4.1); the active model, the model
//! versions, the compatibility of a model and the list of time zones are ports.

mod existing;
mod instant;
mod open;
mod pin;
mod reply;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, PoisonError};

use accipiter_contracts::SessionTicket;
use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::{
    ActiveModels, AdoptedPublications, Clock, CurrentPublication, Identity, ManifestId,
    ModelCompatibility, ModelVersions, ObjectStore, PinRefusal, PortFuture, RequestedPin,
    SessionAnswer, SessionOperation, SessionPin, SessionRefusal, Sessions, TimeZoneNames,
    WorkStore,
};

use crate::publications::Publications;
use crate::tickets::{SessionTickets, TicketRejection};

/// The exact cause of a session route that receives no ticket (SES-2.6, SES-5.7).
const TICKET_MISSING: &str = "ACC_SES_TICKET_MISSING";

/// The configuration of sessions (`[sessions]`, `business_time_zone`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSettings {
    /// `sessions.default_duration_seconds` (SES-3.6).
    pub default_duration_seconds: u32,
    /// `sessions.max_duration_seconds` (SES-3.6).
    pub max_duration_seconds: u32,
    /// `sessions.allow_client_time_zone` (SES-3.3, SES-3.4).
    pub allow_client_time_zone: bool,
    /// `sessions.expiry_margin_seconds`: the margin before `readable_until` (SES-3.7).
    pub expiry_margin_seconds: u32,
    /// `business_time_zone`: the time zone of a session that requests none (SES-3.3).
    pub business_time_zone: String,
}

/// What the session functions read.
pub struct SessionServices {
    /// The publication offered (SES-3.2).
    pub publications: Arc<Publications>,
    /// The list of adopted publications (SES-4.1, SES-6.6).
    pub adoptions: Arc<dyn AdoptedPublications>,
    /// The active model (SES-3.2).
    pub models: Arc<dyn ActiveModels>,
    /// Every registered model version (SES-6.7, SES-7.4).
    pub versions: Arc<dyn ModelVersions>,
    /// Menura's validation of a model against a publication (SES-4.4).
    pub compatibility: Arc<dyn ModelCompatibility>,
    /// The list of time zones (SES-3.3).
    pub time_zones: Arc<dyn TimeZoneNames>,
    /// The clock (ENG-4.2).
    pub clock: Arc<dyn Clock>,
}

/// The session functions of one replica.
pub struct SessionService<D, W> {
    tickets: Arc<SessionTickets<D, W>>,
    services: SessionServices,
    settings: SessionSettings,
    time_zone_names: Mutex<Option<BTreeSet<String>>>,
}

impl<D: ObjectStore, W: WorkStore> SessionService<D, W> {
    /// The session functions over the tickets `tickets`, reading `services`, configured by
    /// `settings`. The list of time zones is read at the first opening that needs it, and again
    /// at each opening until it is read (SES-3.3).
    pub fn new(
        tickets: Arc<SessionTickets<D, W>>,
        services: SessionServices,
        settings: SessionSettings,
    ) -> Self {
        Self {
            tickets,
            services,
            settings,
            time_zone_names: Mutex::new(None),
        }
    }

    /// Reads the list of time zones, unless it was read already (SES-3.3).
    ///
    /// # Errors
    ///
    /// `ACC_SES_UNAVAILABLE` while the list cannot be read.
    async fn time_zone_names(&self) -> Result<BTreeSet<String>, SessionRefusal> {
        let known = self
            .time_zone_names
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(names) = known {
            return Ok(names);
        }
        let names = self
            .services
            .time_zones
            .names()
            .await
            .map_err(|_| SessionRefusal::of(ErrorCode::SesUnavailable))?;
        *self
            .time_zone_names
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(names.clone());
        Ok(names)
    }

    /// Refuses what pins the publication `manifest_id` when it is withdrawn (SES-6.8).
    ///
    /// # Errors
    ///
    /// `ACC_SES_PUBLICATION_WITHDRAWN`.
    fn refuse_withdrawn(&self, manifest_id: Option<&ManifestId>) -> Result<(), SessionRefusal> {
        let publications = &self.services.publications;
        if manifest_id.is_some_and(|id| publications.is_withdrawn(id)) {
            return Err(SessionRefusal::of(ErrorCode::SesPublicationWithdrawn));
        }
        Ok(())
    }

    async fn dispatch(
        &self,
        owner: &Identity,
        operation: &SessionOperation,
        ticket: Option<&SessionTicket>,
    ) -> Result<SessionAnswer, SessionRefusal> {
        if let SessionOperation::Open(body) = operation {
            return self.open(owner, body).await;
        }
        let ticket = ticket.ok_or(SessionRefusal {
            code: ErrorCode::SesTicketInvalid,
            exact: TICKET_MISSING,
        })?;
        match operation {
            SessionOperation::Open(_) | SessionOperation::Describe => {
                self.describe(owner, ticket).await
            }
            SessionOperation::News => self.news(owner, ticket).await,
            SessionOperation::Renew(body) => self.renew(owner, ticket, body).await,
            SessionOperation::Close => self.close(owner, ticket).await,
            SessionOperation::Summary => self.summary(owner, ticket).await,
        }
    }
}

/// The refusal of a ticket that is not accepted: the code of the client, and its exact cause
/// for the audit log (SES-2.6).
fn ticket_refusal(rejection: TicketRejection) -> SessionRefusal {
    SessionRefusal {
        code: rejection.code(),
        exact: rejection
            .cause()
            .map_or_else(|| rejection.code().text(), |cause| cause.text()),
    }
}

impl<D, W> Sessions for SessionService<D, W>
where
    D: ObjectStore + Send + Sync,
    W: WorkStore + Send + Sync,
{
    fn answer<'a>(
        &'a self,
        owner: &'a Identity,
        operation: &'a SessionOperation,
        ticket: Option<&'a SessionTicket>,
    ) -> PortFuture<'a, Result<SessionAnswer, SessionRefusal>> {
        Box::pin(self.dispatch(owner, operation, ticket))
    }

    fn pin<'a>(
        &'a self,
        owner: &'a Identity,
        ticket: &'a SessionTicket,
        requested: RequestedPin<'a>,
    ) -> PortFuture<'a, Result<SessionPin, PinRefusal>> {
        Box::pin(self.pin_query(owner, ticket, requested))
    }
}
