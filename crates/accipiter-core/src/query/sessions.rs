//! The session routes (SES-3 to SES-5, SES-7.2, AUD-2.5): the core identifies the caller,
//! checks the scope, hands the function to the session component and writes the one end record
//! of the request.
//!
//! Every request to a session route has one `request` record, an end record, with
//! `purpose = "query"` and the `operationId` of the route in `asked.action`; it has no start
//! record, because no data leaves. A rejection at any stage is that record with its exact code,
//! the exact cause of an invalid ticket included (SES-2.6, AUD-2.2). An answer is sent only once
//! the store confirms its record; otherwise it is `ACC_AUD_UNAVAILABLE`, and no ticket is
//! delivered (AUD-2.5). The summary of a session (RCP-6.8a) is signed once the session
//! component accepts its ticket, and before its end record.

use std::borrow::Cow;
use std::net::IpAddr;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::{RequestId, SessionTicket};
use accipiter_ports::{
    AuditEvent, Identity, Scope, ScopeInsufficient, SessionEnd, SessionOperation, SessionRecord,
    SessionReply, Status,
};

use super::{QueryPath, Received, Stage, failures, records};
use crate::{AuthenticationFailure, PresentedToken};

/// A request to a session route, as a door received it (AUD-2.5).
#[derive(Debug, Clone)]
pub struct SessionReceived {
    /// The request; its purpose is `query` (AUD-2.1a).
    pub received: Received,
    /// The `operationId` of the route.
    pub action: &'static str,
}

impl SessionReceived {
    /// The identifier of the request (REC-3.1).
    #[must_use]
    pub const fn request_id(&self) -> RequestId {
        self.received.request_id
    }
}

impl QueryPath {
    /// The request `request_id` to the session route whose `operationId` is `action`, received
    /// now at `door` (AUD-2.5).
    #[must_use]
    pub fn received_session(
        &self,
        request_id: RequestId,
        door: Door,
        action: &'static str,
    ) -> SessionReceived {
        SessionReceived {
            received: self.received(request_id, door, Purpose::Query),
            action,
        }
    }

    /// Authenticates the caller of `received` (stage 2). A rejection is the one end record of
    /// the request, with its exact code (AUD-2.2, IDN-11.8).
    ///
    /// # Errors
    ///
    /// [`AuthenticationFailure`] with what the client may see (IDN-11.4).
    pub async fn identify_session(
        &self,
        received: &SessionReceived,
        origin: IpAddr,
        presented: PresentedToken,
    ) -> Result<Identity, AuthenticationFailure> {
        let stage = self.time(&received.received, Stage::Identify);
        let authenticated = self
            .identity
            .authenticate_exactly(&received.request_id(), origin, presented)
            .await;
        drop(stage);
        match authenticated {
            Ok(authenticated) => Ok(self.accepted(authenticated).await),
            Err(refused) => {
                let context = records::context(&received.received, None);
                if !self.grouped(origin, &refused, &context).await {
                    self.record_session(received, None, None, Cow::Borrowed(refused.code))
                        .await;
                }
                Err(refused.failure)
            }
        }
    }

    /// Checks that the caller holds one of the scopes of the session route, `accipiter:query`
    /// or `accipiter:discover` (SES-3.1). A rejection is recorded like any other (AUD-2.2).
    ///
    /// # Errors
    ///
    /// [`ScopeInsufficient`] naming the first scope of the route.
    pub async fn require_session_scopes(
        &self,
        received: &SessionReceived,
        identity: &Identity,
        scopes: &[Scope],
    ) -> Result<(), ScopeInsufficient> {
        let stage = self.time(&received.received, Stage::Identify);
        if scopes
            .iter()
            .any(|scope| identity.require_scope(*scope).is_ok())
        {
            return Ok(());
        }
        let checked = self.identity.require_scopes(
            &received.request_id(),
            identity,
            scopes.get(..1).unwrap_or_default(),
        );
        drop(stage);
        if let Err(refused) = checked {
            self.record_session(
                received,
                Some(identity),
                None,
                Cow::Borrowed(refused.code()),
            )
            .await;
        }
        checked
    }

    /// Records the rejection of `received` with the error `document`, for a check the door
    /// makes itself, such as the form of the body (AUD-2.2).
    pub async fn record_session_rejected(
        &self,
        received: &SessionReceived,
        identity: Option<&Identity>,
        document: &ErrorDocument,
    ) {
        let code = Cow::Owned(document.code.as_str().to_owned());
        self.record_session(received, identity, None, code).await;
    }

    /// Answers the session function `operation` of `received` for `identity`, with the ticket
    /// of `Accipiter-Session` if there is one, and writes its end record (AUD-2.5).
    ///
    /// # Errors
    ///
    /// The document of the first check that fails; `ACC_AUD_UNAVAILABLE` when the store does
    /// not confirm the record of an answer.
    pub async fn session(
        &self,
        received: &SessionReceived,
        identity: &Identity,
        operation: &SessionOperation,
        ticket: Option<&SessionTicket>,
    ) -> Result<SessionReply, Box<ErrorDocument>> {
        let request_id = received.request_id();
        let answered = self
            .components
            .sessions
            .answer(identity, operation, ticket)
            .await;
        match answered {
            Ok(mut answer) => {
                if answer.reply == SessionReply::SummaryAccepted {
                    match self.session_summary(identity, &answer.record).await {
                        Ok(summary) => answer.reply = SessionReply::Summary(summary),
                        Err(code) => {
                            let exact = Cow::Borrowed(code.text());
                            self.record_session(
                                received,
                                Some(identity),
                                Some(&answer.record),
                                exact,
                            )
                            .await;
                            return Err(Box::new(failures::code(code, request_id)));
                        }
                    }
                }
                let event = session_end(received, Some(identity), Some(&answer.record), Status::Ok);
                match self.components.audit.record(&event).await {
                    Ok(_) => Ok(answer.reply),
                    Err(_) => Err(Box::new(failures::code(
                        ErrorCode::AudUnavailable,
                        request_id,
                    ))),
                }
            }
            Err(refusal) => {
                let code = Cow::Borrowed(refusal.exact);
                self.record_session(received, Some(identity), None, code)
                    .await;
                Err(Box::new(failures::code(refusal.code, request_id)))
            }
        }
    }

    /// Records the rejection of `received` with its exact `code`.
    async fn record_session(
        &self,
        received: &SessionReceived,
        identity: Option<&Identity>,
        record: Option<&SessionRecord>,
        code: Cow<'static, str>,
    ) {
        let event = session_end(received, identity, record, Status::Error { code });
        self.record_quietly(&event).await;
    }
}

/// The end record of `received`, about the session of `record` if there is one (AUD-2.5).
fn session_end(
    received: &SessionReceived,
    identity: Option<&Identity>,
    record: Option<&SessionRecord>,
    status: Status,
) -> AuditEvent {
    let mut context = records::context(&received.received, identity);
    context.session_id = record.map(|record| record.session_id.clone());
    AuditEvent::SessionEnd(SessionEnd {
        context,
        action: received.action,
        target: record
            .and_then(|record| record.presented.as_ref())
            .map(|presented| presented.as_str().to_owned()),
        pinned: record.map(|record| record.pinned.clone()),
        status,
        timings_ms: received.received.timings.milliseconds(),
    })
}
