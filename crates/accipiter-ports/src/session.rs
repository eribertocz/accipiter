//! Sessions, as the core sees them (SES-3 to SES-5, SES-7.1, SES-7.2): the five functions of the
//! session routes and the pin of a query that presents a ticket (REC-5.1, SES-7.4) behind one
//! port, [`Sessions`], and the two ports the session component reads,
//! the list of time zones (SES-3.3) and the compatibility of a model with a publication
//! (SES-4.4).
//!
//! The core identifies the caller, checks the scope and writes the end record (AUD-2.5); the
//! session component checks the ticket, opens, describes, renews and closes. For the summary of
//! a session (RCP-6.8a), the session component checks the ticket and the core signs the summary.

use std::collections::BTreeSet;
use std::fmt;

use accipiter_contracts::codes::ErrorCode;
use accipiter_contracts::documents::session::{
    OpenSessionBody, RenewSessionBody, Session, SessionChange,
};
use accipiter_contracts::{SessionTicket, SignedSessionSummary, Timestamp, Uuid};

use crate::{ActiveModel, AdoptedPublication, CatalogDocuments, Identity, Pinned, PortFuture};

/// The function a session route asks, with what its body carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionOperation {
    /// `openSession` (SES-3, SES-4).
    Open(OpenSessionBody),
    /// `describeSession` (SES-5.1).
    Describe,
    /// `sessionNews` (SES-5.2).
    News,
    /// `renewSession` (SES-5.3 to SES-5.6).
    Renew(RenewSessionBody),
    /// `closeSession` (SES-7.2).
    Close,
    /// `sessionSummary` (RCP-6.8, RCP-6.8a).
    Summary,
}

impl SessionOperation {
    /// Whether the function reads a ticket: every one but opening (SES-3.10, SES-5.7).
    #[must_use]
    pub const fn reads_ticket(&self) -> bool {
        !matches!(self, Self::Open(_))
    }
}

/// The news of a session (SES-5.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionNews {
    /// The `jti` of the presented ticket.
    pub session_id: Uuid,
    /// What a renewal at that instant would change: `data`, then `model`.
    pub changed: Vec<SessionChange>,
    /// Whether the ticket is not expired and what it pinned can still be read.
    pub usable: bool,
}

/// What a session route answers.
#[derive(Debug, Clone, PartialEq)]
pub enum SessionReply {
    /// The description of a session, with its ticket when it was opened or renewed.
    Session(Box<Session>),
    /// The news of a session.
    News(SessionNews),
    /// The session is closed: 204 without a body (SES-5.7).
    Closed,
    /// The ticket of a summary is accepted: the core lists the receipts of the session and
    /// signs the summary, with the session and the pin of the record (RCP-6.8a).
    SummaryAccepted,
    /// The signed summary of the session, as the client receives it (RCP-6.8a).
    Summary(SignedSessionSummary),
}

/// What the end record of a session route carries (AUD-2.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRecord {
    /// The session the answer describes: the new one for open and renew, the presented one
    /// otherwise.
    pub session_id: Uuid,
    /// What that session pins.
    pub pinned: Pinned,
    /// For a renewal, the `session_id` of the presented ticket.
    pub presented: Option<Uuid>,
}

/// The answer of a session function, with its record.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionAnswer {
    /// What the client receives.
    pub reply: SessionReply,
    /// What the end record carries.
    pub record: SessionRecord,
}

/// A session function that fails: the code the client receives and the exact code of the end
/// record, which differs only for an invalid ticket (SES-2.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionRefusal {
    /// The code the client receives.
    pub code: ErrorCode,
    /// The exact code the audit log receives.
    pub exact: &'static str,
}

impl SessionRefusal {
    /// A refusal whose exact code is the code the client receives.
    #[must_use]
    pub const fn of(code: ErrorCode) -> Self {
        Self {
            code,
            exact: code.text(),
        }
    }
}

impl fmt::Display for SessionRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code.message())
    }
}

impl std::error::Error for SessionRefusal {}

/// What a query that presents a ticket asks besides it: its own `reference_time` and
/// `time_zone`, which must equal those of the ticket (REC-5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestedPin<'a> {
    /// The `reference_time` of the request, if it carries one.
    pub reference_time: Option<&'a Timestamp>,
    /// The `time_zone` of the request, if it carries one.
    pub time_zone: Option<&'a str>,
}

/// What a valid ticket pinned, as a query uses it at stage 4 (SES-1.1, REC-5.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionPin {
    /// The `jti` of the ticket: what the audit log and the receipt state, never the ticket
    /// (SES-2.8).
    pub session_id: Uuid,
    /// The pinned model version and its registered content, as the compiler reads it. Its
    /// activation instant is not read by the request path; it is the instant of issue of the
    /// ticket.
    pub model: ActiveModel,
    /// The pinned publication, with its manifest facts (SES-6.6).
    pub publication: AdoptedPublication,
    /// The pinned `reference_time`.
    pub reference_time: Timestamp,
    /// The pinned `time_zone`.
    pub time_zone: String,
    /// Whether the session is a session in the past (SES-4.3, RCP-2.5).
    pub past: bool,
}

/// A pin refused: the refusal, and the session of the ticket once its checks of SES-2.4 passed,
/// so that the end record of the request carries it (SES-2.8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinRefusal {
    /// The refusal, with its exact cause.
    pub refusal: SessionRefusal,
    /// The `jti` of a ticket that passed the checks of SES-2.4; `None` for a ticket refused by
    /// them.
    pub session_id: Option<Uuid>,
}

impl From<SessionRefusal> for PinRefusal {
    fn from(refusal: SessionRefusal) -> Self {
        Self {
            refusal,
            session_id: None,
        }
    }
}

/// The functions of the session routes (SES-3 to SES-5, SES-7.2) and the pin of a query.
pub trait Sessions: Send + Sync {
    /// Answers `operation` for the caller `owner`, with the ticket of `Accipiter-Session`, if
    /// the request carried one. A function that reads a ticket and receives none is refused
    /// with `ACC_SES_TICKET_INVALID`, cause `ACC_SES_TICKET_MISSING` (SES-5.7).
    ///
    /// # Errors
    ///
    /// The [`SessionRefusal`] of the first check that fails.
    fn answer<'a>(
        &'a self,
        owner: &'a Identity,
        operation: &'a SessionOperation,
        ticket: Option<&'a SessionTicket>,
    ) -> PortFuture<'a, Result<SessionAnswer, SessionRefusal>>;

    /// What `ticket`, presented by `owner` with a query that asks `requested`, pinned: the
    /// ticket is checked as on the session routes, in the order of SES-2.4; then
    /// `ACC_REC_SESSION_CONFLICT` when `requested` differs from the ticket (REC-5.1); then the
    /// triggers of `ACC_SES_PINNED_STATE_GONE` of stage 4, in the order of SES-7.4.
    ///
    /// # Errors
    ///
    /// The [`PinRefusal`] of the first check that fails, with its exact cause (SES-2.6).
    fn pin<'a>(
        &'a self,
        owner: &'a Identity,
        ticket: &'a SessionTicket,
        requested: RequestedPin<'a>,
    ) -> PortFuture<'a, Result<SessionPin, PinRefusal>>;
}

/// The list of time zones cannot be read yet (SES-3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeZonesUnavailable;

impl fmt::Display for TimeZonesUnavailable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the list of time zones cannot be read")
    }
}

impl std::error::Error for TimeZonesUnavailable {}

/// The IANA names of the time-zone data of the engine (SES-3.3).
pub trait TimeZoneNames: Send + Sync {
    /// Reads the names, compared byte for byte.
    ///
    /// # Errors
    ///
    /// [`TimeZonesUnavailable`] when the list cannot be read now; it is read again at the next
    /// opening.
    fn names(&self) -> PortFuture<'_, Result<BTreeSet<String>, TimeZonesUnavailable>>;
}

/// Whether a model is valid against the catalog state of a publication, in Menura's strict
/// mode (SES-4.4, SES-6.3).
pub trait ModelCompatibility: Send + Sync {
    /// Whether the model `model` is valid against `catalog`.
    fn is_compatible(&self, model: &[u8], catalog: &CatalogDocuments) -> bool;
}
