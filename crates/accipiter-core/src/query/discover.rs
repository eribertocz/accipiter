//! The path of a discover function that executes no query (DIS-1.7a, DIS-1.8): identity, scopes,
//! limits, the check of the request, the model pinned by the ticket or the active one, the work
//! of the function, and the one record of the request.
//!
//! Every function gives only its check and its work; what they all share is here, in the order
//! of DIS-3.1c. The record is an end record with `purpose = "discover"`, the `operationId` of the
//! function in `asked.action`, the pinned model and, in its sealed part, the body of the request
//! (AUD-3.2); an explanation has an `audit_read` record instead (DIS-8.1). There is no start
//! record, because no business data leaves. What the work gives, an answer or a refusal, is
//! answered only once the store confirms its record; otherwise the answer is
//! `ACC_AUD_UNAVAILABLE` (AUD-1.1). Every refusal before the work is decided without it.

use std::net::IpAddr;
use std::sync::Arc;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::{RequestId, SessionTicket, Uuid};
use accipiter_ports::{
    ActiveModel, AdoptedPublication, Identity, PublicationState, ReadAction, RequestedPin, Scope,
    ScopeInsufficient, SealedContent, SecurityContext, Status,
};
use serde_json::{Map, Value};

use super::discover_record::{OpenRecord, Record};
use super::refusal::{Refusal, RefusedAt};
use super::{QueryPath, Received, Stage, failures, pinning, records};
use crate::{AuthenticationFailure, PresentedToken};

/// A discover function that executes no query: its `operationId`, whether it answers without an
/// active model, and the record of its answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscoverFunction {
    action: &'static str,
    needs_model: bool,
    read: Option<ReadAction>,
}

impl DiscoverFunction {
    /// The function whose `operationId` is `action`. Without an active model it answers
    /// `ACC_REC_NO_ACTIVE_MODEL` (DIS-1.8), and its record is an end record (DIS-1.7a).
    #[must_use]
    pub const fn new(action: &'static str) -> Self {
        Self {
            action,
            needs_model: true,
            read: None,
        }
    }

    /// The function `action`, whose answers have an `audit_read` record (DIS-8.1). Any other
    /// end of a request to it has the end record of every function (AUD-2.2).
    #[must_use]
    pub const fn read(action: ReadAction) -> Self {
        Self {
            read: Some(action),
            ..Self::new(action.operation())
        }
    }

    /// The same function, which answers without an active model too, as the capabilities do
    /// (DIS-1.8).
    #[must_use]
    pub const fn without_model(self) -> Self {
        Self {
            needs_model: false,
            ..self
        }
    }
}

/// A request to a discover function, as a door received it (DIS-1.7a).
#[derive(Debug, Clone)]
pub struct DiscoverReceived {
    pub(super) received: Received,
    function: DiscoverFunction,
}

impl DiscoverReceived {
    /// The identifier of the request (REC-3.1).
    #[must_use]
    pub const fn request_id(&self) -> RequestId {
        self.received.request_id
    }

    /// Its record, by `identity` once known.
    pub(super) fn record(&self, identity: Option<&Identity>) -> Record {
        Record::new(&self.received, self.function.action, identity)
    }
}

/// What the check of a request gives (DIS-3.1c).
#[derive(Clone)]
pub struct DiscoverChecked<C> {
    /// The session ticket, if the request presents one (DIS-2.6).
    pub ticket: Option<SessionTicket>,
    /// The checked request, for the work.
    pub request: C,
}

/// What a discover function works on, pinned until the request ends (REC-5.2, DIS-2.6).
#[derive(Debug, Clone)]
pub struct DiscoverPin {
    /// The session of the ticket, if the request presented one.
    pub session_id: Option<Uuid>,
    /// The model of the ticket, or the active model; `None` only without an active model, for a
    /// function that answers without one.
    pub model: Option<ActiveModel>,
    /// The publication of the ticket, or the one offered at that instant. The path does not
    /// require one: a function that needs it asks for [`DiscoverPin::adopted`] (DIS-1.8).
    pub publication: PublicationState,
    request_id: RequestId,
}

impl DiscoverPin {
    /// The pinned model, for a function that needs one.
    ///
    /// # Errors
    ///
    /// The document of `ACC_REC_NO_ACTIVE_MODEL` without one (REC-5.3).
    pub fn active(&self) -> Result<&ActiveModel, Box<ErrorDocument>> {
        self.model
            .as_ref()
            .ok_or_else(|| self.refused(ErrorCode::RecNoActiveModel))
    }

    /// The adopted publication, for a function that needs one (DIS-1.8).
    ///
    /// # Errors
    ///
    /// The document of `ACC_REC_NO_DATA_PUBLICATION` without one (REC-5.3).
    pub fn adopted(&self) -> Result<&AdoptedPublication, Box<ErrorDocument>> {
        self.publication
            .require()
            .map_err(|code| self.refused(code))
    }

    fn refused(&self, code: ErrorCode) -> Box<ErrorDocument> {
        Box::new(failures::code(code, self.request_id))
    }
}

impl QueryPath {
    /// The request `request_id` to `function`, received now at `door` (AUD-2.1a).
    #[must_use]
    pub fn received_discover(
        &self,
        request_id: RequestId,
        door: Door,
        function: DiscoverFunction,
    ) -> DiscoverReceived {
        let mut received = self.received(request_id, door, Purpose::Discover);
        received.action = Some(function.action);
        DiscoverReceived { received, function }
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
            received.record(None).event(status)
        })
        .await
    }

    /// Checks that the caller holds one of the scopes of the function (DIS-1.6, DIS-8.1); a
    /// function without scopes takes any caller (DIS-7.2). A rejection is recorded like any
    /// other (AUD-2.2).
    ///
    /// # Errors
    ///
    /// [`ScopeInsufficient`] naming the first scope of the function.
    pub async fn require_discover_scopes(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        scopes: &[Scope],
    ) -> Result<(), ScopeInsufficient> {
        self.require_one_scope(&received.received, identity, scopes, |status| {
            received.record(Some(identity)).event(status)
        })
        .await
    }

    /// Records the rejection of `received` with the error `document`, for a check the door
    /// makes itself before it calls [`QueryPath::discover`], such as the size of the body
    /// (AUD-2.2).
    pub async fn record_discover_rejected(
        &self,
        received: &DiscoverReceived,
        identity: Option<&Identity>,
        document: &ErrorDocument,
    ) {
        let status = records::error_status(document);
        self.record_quietly(&received.record(identity).event(status))
            .await;
    }

    /// Answers `received` of `identity` with what `work` gives, once the record of the request
    /// is confirmed (DIS-1.7a). In the order of DIS-3.1c: the limits of the user, `check`, the
    /// session or the active model, and `work`, which runs only when nothing refused the request
    /// before. `check` and `work` give their refusals as error documents. `body` is the body of
    /// the request, if it has one: only the sealed part of the record holds it, without its
    /// member `session` (AUD-3.2).
    ///
    /// A request dropped before its end is recorded as cancelled (REC-11.1).
    ///
    /// # Errors
    ///
    /// The document of the first check that fails, recorded with its exact code: a limit
    /// (LIM-3.1), the refusal of `check`, an invalid ticket (SES-2.6),
    /// `ACC_REC_NO_ACTIVE_MODEL` (REC-5.3), or the refusal of `work`; `ACC_AUD_UNAVAILABLE` when
    /// the store does not confirm the record of what `work` gave.
    pub async fn discover<C, T, W, F>(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        body: Option<&Map<String, Value>>,
        check: impl FnOnce() -> Result<DiscoverChecked<C>, Box<ErrorDocument>>,
        work: W,
    ) -> Result<T, Box<ErrorDocument>>
    where
        W: FnOnce(DiscoverPin, C) -> F,
        F: Future<Output = Result<T, Box<ErrorDocument>>>,
    {
        let work = async |pin, asked| work(pin, asked).await.map_err(Refusal::from);
        self.discover_or_refuse(received, identity, body, check, work)
            .await
    }

    /// As [`QueryPath::discover`], for a `work` whose refusals may carry the warnings of the
    /// compiler, which the record of the request holds (REC-6.6, AUD-2.2).
    pub(super) async fn discover_or_refuse<C, T, W, F>(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        body: Option<&Map<String, Value>>,
        check: impl FnOnce() -> Result<DiscoverChecked<C>, Box<ErrorDocument>>,
        work: W,
    ) -> Result<T, Box<ErrorDocument>>
    where
        W: FnOnce(DiscoverPin, C) -> F,
        F: Future<Output = Result<T, Refusal>>,
    {
        let mut open = self.open_discover(received, identity, body);
        // Held until the record is written: the request is in progress until then (LIM-4.3).
        let mut slot = None;
        let ended = async {
            slot = Some(self.limit(&received.received, identity)?);
            let checked = self.read_request(&received.received, check)?;
            let ticket = checked.ticket.as_ref();
            let pinned = self.pin_discover(received, identity, ticket).await;
            open.pinned(&pinned);
            work(pinned.map_err(|(refusal, _)| refusal)?, checked.request)
                .await
                .map_err(RefusedAt::ByWork)
        }
        .await;
        self.conclude(received, identity, open, ended).await
    }

    /// The record of `received` of `identity`, open until the request ends. `body` is only in
    /// its sealed part, without its member `session` (AUD-3.2).
    pub(super) fn open_discover(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        body: Option<&Map<String, Value>>,
    ) -> OpenRecord {
        let mut record = received.record(Some(identity));
        record.end.sealed =
            body.map(|body| SealedContent::of_body(body.clone(), SecurityContext::of(identity)));
        OpenRecord::new(
            Arc::clone(&self.components),
            record,
            self.deliveries.begin(),
        )
    }

    /// Gives what the request `ended` with, once `open`, its record, is written.
    ///
    /// # Errors
    ///
    /// The refusal of `ended`, or `ACC_AUD_UNAVAILABLE` when the store does not confirm the
    /// record of what the work gave (DIS-1.7a).
    pub(super) async fn conclude<T>(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        open: OpenRecord,
        ended: Result<T, RefusedAt>,
    ) -> Result<T, Box<ErrorDocument>> {
        let read = received.function.read;
        let (confirmed, answer) = match ended {
            Ok(answer) => {
                let written = open.write(|record| match read {
                    Some(action) => record.read(action, identity),
                    None => record.event(Status::Ok),
                });
                (written.await, Ok(answer))
            }
            Err(RefusedAt::ByWork(refusal)) => {
                let written = open.write(|record| record.refused(&refusal));
                (written.await, Err(refusal.document))
            }
            Err(RefusedAt::Before(refusal)) => {
                return Err(self
                    .refuse_discover(received, identity, open, refusal)
                    .await);
            }
        };
        if confirmed {
            return answer;
        }
        let unavailable = failures::code(ErrorCode::AudUnavailable, received.request_id());
        Err(Box::new(unavailable))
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
            let model = if received.function.needs_model {
                let model = pinning::active_model(components, request_id).await;
                model.map(Some)
            } else {
                pinning::model_offered(components, request_id).await
            };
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
            model: Some(pinned.model),
            publication: PublicationState::Adopted(pinned.publication),
            request_id,
        })
    }

    /// Records a refusal decided before the work with its exact code, or counts it in the
    /// record of its origin and minute (AUD-2.2, AUD-2.3), and gives its error document: it is
    /// answered as a query is, also when the store does not confirm the record.
    pub(super) async fn refuse_discover(
        &self,
        received: &DiscoverReceived,
        identity: &Identity,
        open: OpenRecord,
        refusal: Refusal,
    ) -> Box<ErrorDocument> {
        let context = records::context(&received.received, Some(identity));
        if self
            .refusal_grouped(&received.received, &refusal.document, &context)
            .await
        {
            open.counted_elsewhere();
        } else {
            open.write(|record| record.refused(&refusal)).await;
        }
        refusal.document
    }
}
