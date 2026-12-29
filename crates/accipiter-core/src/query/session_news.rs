//! A session with its news, asked in one request (MCP-3.8): the answers of the functions
//! `describeSession` and `sessionNews` (SES-5.1, SES-5.2), with the one end record of the
//! request, whose action is that of `received` (AUD-2.5).

use std::borrow::Cow;

use accipiter_contracts::SessionTicket;
use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::error::ErrorDocument;
use accipiter_contracts::documents::session::Session;
use accipiter_ports::{
    Identity, SessionNews, SessionOperation, SessionRecord, SessionRefusal, SessionReply, Status,
};

use super::sessions::session_end;
use super::{QueryPath, SessionReceived, failures};

/// A session, its news and what the end record carries.
type Described = (Box<Session>, SessionNews, SessionRecord);

impl QueryPath {
    /// Answers `received` of `identity` with the session of `ticket` and its news.
    ///
    /// # Errors
    ///
    /// The document of the first of the two functions that fails, recorded with its exact code;
    /// `ACC_AUD_UNAVAILABLE` when the store does not confirm the record of the answer.
    pub async fn session_with_news(
        &self,
        received: &SessionReceived,
        identity: &Identity,
        ticket: &SessionTicket,
    ) -> Result<(Box<Session>, SessionNews), Box<ErrorDocument>> {
        let request_id = received.request_id();
        match self.described_with_news(identity, ticket).await {
            Ok((session, news, record)) => {
                let event = session_end(received, Some(identity), Some(&record), Status::Ok);
                if self.components.audit.record(&event).await.is_ok() {
                    return Ok((session, news));
                }
                let unavailable = failures::code(ErrorCode::AudUnavailable, request_id);
                Err(Box::new(unavailable))
            }
            Err(refusal) => {
                let code = Cow::Borrowed(refusal.exact);
                let event = session_end(received, Some(identity), None, Status::Error { code });
                self.record_quietly(&event).await;
                Err(Box::new(failures::code(refusal.code, request_id)))
            }
        }
    }

    /// What the two functions answer to `identity` for `ticket`, or the refusal of the first one
    /// that fails.
    async fn described_with_news(
        &self,
        identity: &Identity,
        ticket: &SessionTicket,
    ) -> Result<Described, SessionRefusal> {
        let sessions = &self.components.sessions;
        let describe = SessionOperation::Describe;
        let described = sessions.answer(identity, &describe, Some(ticket)).await?;
        let news = SessionOperation::News;
        let news = sessions.answer(identity, &news, Some(ticket)).await?;
        match (described.reply, news.reply) {
            (SessionReply::Session(session), SessionReply::News(news)) => {
                Ok((session, news, described.record))
            }
            _ => Err(SessionRefusal {
                code: ErrorCode::Internal,
                exact: ErrorCode::Internal.text(),
            }),
        }
    }
}
