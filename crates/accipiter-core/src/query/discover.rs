//! The path of a discover function that executes no query (DIS-1.7a, DIS-1.8): identity, scopes,
//! limits, the model pinned by the ticket or the active one, the work of the function, and the
//! one end record of the request.
//!
//! Every function gives only its work; what they all share is here. The record has
//! `purpose = "discover"`, the `operationId` of the function in `asked.action`, the pinned model
//! and, in its sealed part, the body of the request (AUD-3.2). It has no start record, because no
//! business data leaves. An answer is given only once the store confirms its record; otherwise it
//! is `ACC_AUD_UNAVAILABLE` (AUD-1.1). Every refusal before the work is decided without it.

use std::net::IpAddr;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door;
use accipiter_contracts::discover::DiscoverRejection;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::{RequestId, SessionTicket, Uuid};
use accipiter_ports::{
    ActiveModel, AdoptedPublication, AuditEvent, DiscoverEnd, Identity, PublicationState,
    RequestedPin, Scope, ScopeInsufficient, SealedContent, SecurityContext, Status,
};
use serde_json::{Map, Value};

use super::admission::Refusal;
use super::{QueryPath, Received, Stage, failures, pinning, records};
use crate::{AuthenticationFailure, PresentedToken};

/// A request to a discover function, as a door received it (DIS-1.7a).
#[derive(Debug, Clone)]
pub struct DiscoverReceived {
    received: Received,
    action: &'static str,
}

impl DiscoverReceived {
    /// The identifier of the request (REC-3.1).
    #[must_use]
    pub const fn request_id(&self) -> RequestId {
        self.received.request_id
    }

    /// The request as any function receives it, whose reading a door times (AUD-3.1).
    #[must_use]
    pub const fn received(&self) -> &Received {
        &self.received
    }
}

/// What a request to a discover function carries besides its caller.
#[derive(Clone, Copy, Default)]
pub struct DiscoverAsked<'a> {
    /// Why the door rejects the form of the request, if it does: that answers after the limits
    /// and before the pin, and no work runs (DIS-3.1c).
    pub rejected: Option<&'a DiscoverRejection>,
    /// The session ticket, if it presents one (DIS-2.6).
    pub ticket: Option<&'a SessionTicket>,
    /// Its body, if the function has one: only the sealed part of the record holds it, without
    /// its member `session` (AUD-3.2).
    pub body: Option<&'a Map<String, Value>>,
}

/// What a discover function works on, pinned until the request ends (REC-5.2, DIS-2.6).
#[derive(Debug, Clone)]
pub struct DiscoverPin {
    /// The session of the ticket, if the request presented one.
    pub session_id: Option<Uuid>,
    /// The model of the ticket, or the active model.
    pub model: ActiveModel,
    /// The publication of the ticket, or the one offered at that instant. The path does not
    /// require one: a function that needs it asks for [`DiscoverPin::adopted`] (DIS-1.8).
    pub publication: PublicationState,
    request_id: RequestId,
}

impl DiscoverPin {
    /// The adopted publication, for a function that needs one (DIS-1.8).
    ///
    /// # Errors
    ///
    /// The document of `ACC_REC_NO_DATA_PUBLICATION` without one (REC-5.3).
    pub fn adopted(&self) -> Result<&AdoptedPublication, Box<ErrorDocument>> {
        self.publication
            .require()
            .map_err(|code| Box::new(failures::code(code, self.request_id)))
    }
}

impl QueryPath {
    /// The request `request_id` to the discover function whose `operationId` is `action`,
    /// received now at `door` (AUD-2.1a).
    #[must_use]
    pub fn received_discover(
        &self,
        request_id: RequestId,
        door: Door,
        action: &'static str,
    ) -> DiscoverReceived {
        DiscoverReceived {
            received: self.received(request_id, door, Purpose::Discover),
            action,
        }
    }

    /// Authenticates the caller of `received` (stage 2). A rejection is the one end record of
    /// the request, with its exact code (AUD-2.2, IDN-11.8).
    ///
    /// # Errors
    ///
    /// [`AuthenticationFailure`] with what the client may see (IDN-11.4).
    pub async fn identify_discover(
        &self,
        received: &DiscoverReceived,
        origin: IpAddr,
        presented: PresentedToken,
    ) -> Result<Identity, AuthenticationFailure> {
        self.identify_recorded(&received.received, origin, presented, |status| {
            Record::new(received, None).event(status)
        })
        .await
    }

    /// Checks that the caller holds every scope of the function (DIS-1.6). A rejection is
    /// recorded like any other (AUD-2.2).
    ///
    /// # Errors
    ///
    /// [`ScopeInsufficient`] naming the first missing scope.
    pub async fn require_discover_scopes(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        scopes: &[Scope],
    ) -> Result<(), ScopeInsufficient> {
        self.require_scopes_recorded(&received.received, identity, scopes, |status| {
            Record::new(received, Some(identity)).event(status)
        })
        .await
    }

    /// Answers `received` of `identity` with what `work` gives, after the limits of the user and
    /// the pin (DIS-1.8), once the record of the request is confirmed (DIS-1.7a). `work` runs
    /// only when nothing refused the request before; it gives its own refusals as error
    /// documents.
    ///
    /// # Errors
    ///
    /// The document of the first check that fails, recorded with its exact code: a limit
    /// (LIM-3.1), the form of the request (DIS-3.1b), an invalid ticket (SES-2.6), `ACC_REC_NO_ACTIVE_MODEL` (REC-5.3), or the
    /// refusal of `work`; `ACC_AUD_UNAVAILABLE` when the store does not confirm the record of an
    /// answer.
    pub async fn discover<T, W, F>(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        asked: DiscoverAsked<'_>,
        work: W,
    ) -> Result<T, Box<ErrorDocument>>
    where
        W: FnOnce(DiscoverPin) -> F,
        F: Future<Output = Result<T, Box<ErrorDocument>>>,
    {
        let mut record = Record::new(received, Some(identity));
        record.seal(asked.body, identity);
        let slot = match self.limit(&received.received, identity) {
            Ok(slot) => slot,
            Err(document) => return Err(self.refuse_discover(record, document.into()).await),
        };
        if let Some(rejection) = asked.rejected {
            let request_id = received.request_id();
            let document = failures::document(rejection.error(request_id), request_id);
            return Err(self.refuse_discover(record, document.into()).await);
        }
        let answered = match self.pin_discover(received, identity, asked.ticket).await {
            Ok(pin) => {
                record.pinned(&pin);
                work(pin).await.map_err(Refusal::from)
            }
            Err((refusal, session_id)) => {
                record.end.context.session_id = session_id;
                Err(refusal)
            }
        };
        let answer = match answered {
            Ok(answer) => answer,
            Err(refusal) => return Err(self.refuse_discover(record, refusal).await),
        };
        let confirmed = self
            .components
            .audit
            .record(&record.event(Status::Ok))
            .await;
        drop(slot);
        match confirmed {
            Ok(_) => Ok(answer),
            Err(_) => Err(Box::new(failures::code(
                ErrorCode::AudUnavailable,
                received.request_id(),
            ))),
        }
    }

    /// Records the rejection of `received` with the error `document`, for a check the door makes
    /// itself before the function, such as the media type of the body (AUD-2.2).
    pub async fn record_discover_rejected(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        document: &ErrorDocument,
    ) {
        let record = Record::new(received, Some(identity));
        let event = record.event(records::error_status(document));
        self.record_quietly(&event).await;
    }

    /// Stage 4: what `ticket` pinned, or the active model and the publication offered now. A
    /// refusal carries the session of a ticket that passed its checks (SES-2.8).
    async fn pin_discover(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        ticket: Option<&SessionTicket>,
    ) -> Result<DiscoverPin, (Refusal, Option<Uuid>)> {
        let request_id = received.request_id();
        let components = &self.components;
        let _stage = self.time(&received.received, Stage::Pin);
        let Some(ticket) = ticket else {
            let model = pinning::active_model(components, request_id).await;
            return Ok(DiscoverPin {
                session_id: None,
                model: model.map_err(|document| (document.into(), None))?,
                publication: components.publication.current(),
                request_id,
            });
        };
        let requested = RequestedPin {
            reference_time: None,
            time_zone: None,
        };
        let pinned =
            pinning::ticket_pin(components, identity, ticket, requested, request_id).await?;
        Ok(DiscoverPin {
            session_id: Some(pinned.session_id),
            model: pinned.model,
            publication: PublicationState::Adopted(pinned.publication),
            request_id,
        })
    }

    /// Records the refusal of the request of `record` with its exact code, or counts it in the
    /// record of its origin and minute (AUD-2.2, AUD-2.3), and gives its error document.
    async fn refuse_discover(&self, record: Record<'_>, refusal: Refusal) -> Box<ErrorDocument> {
        if !self
            .refusal_grouped(record.received, &refusal.document, &record.end.context)
            .await
        {
            self.record_quietly(&record.event(refusal.status())).await;
        }
        refusal.document
    }
}

/// The one record of a request, as it is known so far, and the request, whose times it takes
/// when it is written.
struct Record<'a> {
    end: Box<DiscoverEnd>,
    received: &'a Received,
}

impl<'a> Record<'a> {
    fn new(received: &'a DiscoverReceived, identity: Option<&Identity>) -> Self {
        let end = DiscoverEnd {
            context: records::context(&received.received, identity),
            action: received.action,
            model: None,
            sealed: None,
            status: Status::Ok,
            timings_ms: std::collections::BTreeMap::new(),
        };
        Self {
            end: Box::new(end),
            received: &received.received,
        }
    }

    /// Takes the body of the request and the security context of `identity` (AUD-3.2).
    fn seal(&mut self, body: Option<&Map<String, Value>>, identity: &Identity) {
        self.end.sealed =
            body.map(|body| SealedContent::of_body(body.clone(), SecurityContext::of(identity)));
    }

    /// Takes the model and the session of `pin`.
    fn pinned(&mut self, pin: &DiscoverPin) {
        self.end.model = Some(pin.model.version().clone());
        self.end.context.session_id.clone_from(&pin.session_id);
    }

    /// The event of the record, with `status` and the time of the stages that ran.
    fn event(mut self, status: Status) -> AuditEvent {
        self.end.status = status;
        self.end.timings_ms = self.received.timings.milliseconds();
        AuditEvent::DiscoverEnd(self.end)
    }
}
