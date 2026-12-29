//! The tools of the sessions: opening one, describing it with its news, and renewing it (SES-3,
//! SES-5).

use accipiter_contracts::SessionTicket;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::stage_one::Rejection;
use accipiter_core::SessionReceived;
use accipiter_core::interfaces::{SessionOperation, SessionReply};
use accipiter_functions::sessions::{news_value, read_opening, read_renewal};
use accipiter_functions::{RequestBody, rejection_document};
use serde_json::json;

use super::{Answer, Call};

impl Call {
    /// The new session, with its ticket (SES-3.10).
    pub(super) async fn open_session(&self) -> Answer {
        let body = self.body(&self.arguments)?;
        let operation = self
            .read_operation(|| read_opening(RequestBody::Read(&body)))
            .await?;
        self.session(&operation).await
    }

    /// The session of the ticket with the current model and publication (SES-5.4).
    pub(super) async fn renew_session(&self) -> Answer {
        let mut members = self.arguments.clone();
        // The function takes the ticket outside its body.
        members.remove("session");
        let body = self.body(&members)?;
        let operation = self
            .read_operation(|| read_renewal(RequestBody::Read(&body)))
            .await?;
        self.session(&operation).await
    }

    /// The session of the ticket and its news, in one answer (MCP-3.8).
    pub(super) async fn describe_session(&self) -> Answer {
        let ticket = self.ticket().unwrap_or_else(SessionTicket::unreadable);
        let path = &self.shared.path;
        let (session, news) = path
            .session_with_news(&self.session_received(), &self.identity, &ticket)
            .await?;
        Ok(json!({"news": news_value(&news), "session": self.document(&session)?}))
    }

    fn session_received(&self) -> SessionReceived {
        self.received.to_session(self.tool.operation())
    }

    /// The operation that `read` reads, or the document of what is wrong with it, recorded as the
    /// end of the request (AUD-2.2).
    async fn read_operation(
        &self,
        read: impl FnOnce() -> Result<SessionOperation, Rejection>,
    ) -> Result<SessionOperation, Box<ErrorDocument>> {
        let received = self.session_received();
        let path = &self.shared.path;
        match path.read_request(&received.received, read) {
            Ok(operation) => Ok(operation),
            Err(rejection) => {
                let document = rejection_document(&rejection, self.request_id());
                path.record_session_rejected(&received, Some(&self.identity), &document)
                    .await;
                Err(document)
            }
        }
    }

    /// The session that `operation` answers.
    async fn session(&self, operation: &SessionOperation) -> Answer {
        let received = self.session_received();
        let ticket = self.ticket();
        let path = &self.shared.path;
        match path
            .session(&received, &self.identity, operation, ticket.as_ref())
            .await?
        {
            SessionReply::Session(session) => self.document(&session),
            _ => Err(self.internal()),
        }
    }
}
