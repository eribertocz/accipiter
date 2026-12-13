//! The session functions behind the core: they answer what a test sets, and keep each call.

use std::sync::Mutex;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::{SessionTicket, Timestamp, Uuid};
use accipiter_ports::{
    Identity, PinRefusal, Pinned, PortFuture, RequestedPin, SessionAnswer, SessionNews,
    SessionOperation, SessionPin, SessionRecord, SessionRefusal, SessionReply, Sessions,
};

/// The session the answers of [`TestSessions`] describe, and the one a renewal presents.
pub const SESSION_ID: &str = "0193a1b0-1111-7222-8333-444455556666";
pub const PRESENTED_ID: &str = "0193a1b0-0000-7222-8333-444455556666";

/// The reference time a ticket of [`TestSessions`] pins.
pub const PINNED_REFERENCE_TIME: &str = "2026-12-01T08:00:00-04:00";
/// The time zone a ticket of [`TestSessions`] pins.
pub const PINNED_TIME_ZONE: &str = "America/La_Paz";

/// What a query asked of [`TestSessions::pin`]: the ticket, and the reference time and time
/// zone of the request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinCall {
    pub ticket: String,
    pub reference_time: Option<String>,
    pub time_zone: Option<String>,
}

/// Answers the result a test sets; by default the news of [`SESSION_ID`], recorded as a
/// renewal of [`PRESENTED_ID`]; and for a query, the pin of [`SESSION_ID`] over the model `b`
/// and the second publication, in the past.
pub struct TestSessions {
    pub answer: Mutex<Result<SessionAnswer, SessionRefusal>>,
    pub calls: Mutex<Vec<(SessionOperation, Option<String>)>>,
    pub pinned: Mutex<Result<SessionPin, PinRefusal>>,
    pub pins: Mutex<Vec<PinCall>>,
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
            pinned: Mutex::new(Ok(SessionPin {
                session_id: uuid(SESSION_ID),
                model: super::model('b'),
                publication: super::publication_of(super::PINNED_MANIFEST, super::pinned_tables()),
                reference_time: Timestamp::try_from(PINNED_REFERENCE_TIME.to_owned()).unwrap(),
                time_zone: PINNED_TIME_ZONE.to_owned(),
                past: true,
            })),
            pins: Mutex::new(Vec::new()),
        }
    }
}

impl TestSessions {
    /// Refuses every call with `code`, recorded as `exact`.
    pub fn refuse(&self, code: ErrorCode, exact: &'static str) {
        *self.answer.lock().unwrap() = Err(SessionRefusal { code, exact });
    }

    /// Refuses every pin of a query with `code`, recorded as `exact`, for a ticket refused by
    /// its checks.
    pub fn refuse_pin(&self, code: ErrorCode, exact: &'static str) {
        *self.pinned.lock().unwrap() = Err(SessionRefusal { code, exact }.into());
    }

    /// Refuses every pin of a query with `code`, for a ticket of [`SESSION_ID`] that passed its
    /// checks.
    pub fn refuse_valid_pin(&self, code: ErrorCode) {
        *self.pinned.lock().unwrap() = Err(PinRefusal {
            refusal: SessionRefusal::of(code),
            session_id: Some(uuid(SESSION_ID)),
        });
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

    fn pin<'a>(
        &'a self,
        _owner: &'a Identity,
        ticket: &'a SessionTicket,
        requested: RequestedPin<'a>,
    ) -> PortFuture<'a, Result<SessionPin, PinRefusal>> {
        self.pins.lock().unwrap().push(PinCall {
            ticket: ticket.as_str().to_owned(),
            reference_time: requested
                .reference_time
                .map(|time| time.as_str().to_owned()),
            time_zone: requested.time_zone.map(str::to_owned),
        });
        let pinned = self.pinned.lock().unwrap().clone();
        Box::pin(async move { pinned })
    }
}
