//! The session functions behind the core: they answer what a test sets, and keep each call.

use std::sync::Mutex;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::{SessionTicket, Uuid};
use accipiter_ports::{
    Identity, Pinned, PortFuture, SessionAnswer, SessionNews, SessionOperation, SessionRecord,
    SessionRefusal, SessionReply, Sessions,
};

/// The session the answers of [`TestSessions`] describe, and the one a renewal presents.
pub const SESSION_ID: &str = "0193a1b0-1111-7222-8333-444455556666";
pub const PRESENTED_ID: &str = "0193a1b0-0000-7222-8333-444455556666";

/// Answers the result a test sets; by default the news of [`SESSION_ID`], recorded as a
/// renewal of [`PRESENTED_ID`].
pub struct TestSessions {
    pub answer: Mutex<Result<SessionAnswer, SessionRefusal>>,
    pub calls: Mutex<Vec<(SessionOperation, Option<String>)>>,
}

impl Default for TestSessions {
    fn default() -> Self {
        Self {
            answer: Mutex::new(Ok(SessionAnswer {
                reply: SessionReply::News(SessionNews {
                    session_id: uuid(SESSION_ID),
                    changed: Vec::new(),
                    usable: true,
                }),
                record: SessionRecord {
                    session_id: uuid(SESSION_ID),
                    pinned: Pinned {
                        model: "a".repeat(64),
                        manifest_id: super::MANIFEST.to_owned(),
                        reference_time: "2027-01-15T08:00:00.000000Z".to_owned(),
                        time_zone: super::BUSINESS_TIME_ZONE.to_owned(),
                    },
                    presented: Some(uuid(PRESENTED_ID)),
                },
            })),
            calls: Mutex::new(Vec::new()),
        }
    }
}

impl TestSessions {
    /// Refuses every call with `code`, recorded as `exact`.
    pub fn refuse(&self, code: ErrorCode, exact: &'static str) {
        *self.answer.lock().unwrap() = Err(SessionRefusal { code, exact });
    }
}

fn uuid(text: &str) -> Uuid {
    Uuid::try_from(text.to_owned()).unwrap()
}

impl Sessions for TestSessions {
    fn answer<'a>(
        &'a self,
        _owner: &'a Identity,
        operation: &'a SessionOperation,
        ticket: Option<&'a SessionTicket>,
    ) -> PortFuture<'a, Result<SessionAnswer, SessionRefusal>> {
        let ticket = ticket.map(|ticket| ticket.as_str().to_owned());
        self.calls.lock().unwrap().push((operation.clone(), ticket));
        let answer = self.answer.lock().unwrap().clone();
        Box::pin(async move { answer })
    }
}
