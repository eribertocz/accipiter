//! The events the other crates hand the audit component (AUD-1.5, AUD-2.1).
//!
//! Every field is a name, an identifier, a count or a code. None can hold a token, a whole
//! ticket, a credential, a key or the SQL (AUD-1.4, AUD-3.3), and the identity keeps the names of
//! the attributes, never their values (AUD-4.3). The one exception is the [`SealedContent`] of a
//! start record, or of the one record of a discover function, with the values of the request and
//! of the security context, which the audit component writes only encrypted (AUD-3.2, AUD-5).
//! The filter of a read of the audit log is kept in its `audit_read` record (AUD-2.4): names,
//! instants, codes and the user filtered on, never a data value.

use std::borrow::Cow;
use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::{AskedFilter, DiscoverEnd, IssuerChange, SealedContent, SecurityRecord};
use crate::{Identity, UserType};
use accipiter_contracts::common::{Door, Lane};
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::{RequestId, Uuid};

/// One event to record.
#[derive(Debug, Clone, PartialEq)]
pub enum AuditEvent {
    /// The start of a request, after stage 6 and before stage 7 (REC-11.2, AUD-3.5); boxed, as
    /// the largest event by far.
    RequestStart(Box<RequestStart>),
    /// The end of a request that started.
    RequestEnd(RequestEnd),
    /// A request rejected at any stage: its one record, an end record with its exact code
    /// (AUD-2.2).
    Rejection {
        /// The request.
        context: RequestContext,
        /// The exact code, for example an identity code that only the audit log receives
        /// (IDN-11.4).
        code: &'static str,
    },
    /// The one record of a request to a session route, an end record, whatever its outcome
    /// (AUD-2.5).
    SessionEnd(SessionEnd),
    /// The one record of a request to a discover function that executes no query, an end record,
    /// whatever its outcome (DIS-1.7a).
    DiscoverEnd(Box<DiscoverEnd>),
    /// The start record of an administration action that passed its checks, confirmed before
    /// the action is applied (ADM-1.2, AUD-3.5).
    AdminStart(AdminAction),
    /// The end record of an administration action, with its outcome; the one record of an
    /// action rejected at any stage (ADM-1.2, AUD-2.2).
    AdminEnd {
        /// The action.
        action: AdminAction,
        /// Its outcome.
        status: Status,
    },
    /// A `system` event. The start-up record is written by the component itself.
    System(SystemEvent),
    /// A `security` event, not the outcome of one request (AUD-2.1, AUD-2.2).
    Security(SecurityRecord),
    /// A read of the audit log, recorded before it is delivered (AUD-2.4).
    AuditRead(AuditRead),
    /// The `system` record of an alarm that opens or closes (OPS-5.7): `asked.action = "alarm"`,
    /// `asked.target` the type of the closed list of ADM-6.3, and
    /// `outcome = {"status": "ok", "alarm": "open"}` or `"closed"`, with no detail.
    Alarm {
        /// The alarm type, for example `regeneration_mismatch` (RCP-5.2).
        alarm_type: &'static str,
        /// Whether it opens or closes. An alarm without a closing condition never closes.
        change: AlarmChange,
    },
    /// The `system` record of an expiry (AUD-9.5, AUD-9.9): `asked.action = "audit_expired"`.
    AuditExpired {
        /// `asked.periods`: the UTC days removed, `YYYY-MM-DD`, ascending.
        periods: Vec<String>,
    },
    /// The `system` record of a change of the trusted issuers (AUD-3.6):
    /// `asked.action = "issuers_changed"` and `asked.changes`, sorted by issuer `id`.
    IssuersChanged {
        /// `asked.changes`.
        changes: Vec<IssuerChange>,
    },
}

/// What happens to an alarm (OPS-5.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AlarmChange {
    /// `open`: it is counted on `accipiter_alarms_total` too.
    Opened,
    /// `closed`.
    Closed,
}

/// The function whose record is an `audit_read` one, and its `asked.action`: those that read the
/// audit log (AUD-2.4), and the explanation of a question (DIS-8.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReadAction {
    /// `searchAudit` (AUD-8.1a).
    SearchAudit,
    /// `myQueries` (AUD-8.2a).
    MyQueries,
    /// `verifyAudit` (AUD-8.3a).
    VerifyAudit,
    /// `usage` (AUD-8.5a).
    Usage,
    /// `getFullReceipt`, the auditor level of a receipt (RCP-6.4a, RCP-6.6).
    GetFullReceipt,
    /// `getTechnicalReceipt`, the operator level of a receipt (RCP-6.5a, RCP-6.6).
    GetTechnicalReceipt,
    /// `compareReceipts`, by an auditor over a request of another identity (RCP-6.7a).
    CompareReceipts,
    /// `explain`, whose answer names access rules (DIS-8.1).
    Explain,
}

impl ReadAction {
    /// The `operationId` of its route.
    #[must_use]
    pub const fn operation(self) -> &'static str {
        match self {
            Self::SearchAudit => "searchAudit",
            Self::MyQueries => "myQueries",
            Self::VerifyAudit => "verifyAudit",
            Self::Usage => "usage",
            Self::GetFullReceipt => "getFullReceipt",
            Self::GetTechnicalReceipt => "getTechnicalReceipt",
            Self::CompareReceipts => "compareReceipts",
            Self::Explain => "explain",
        }
    }
}

/// A read of the audit log: who read and which filter was used (AUD-2.4).
#[derive(Debug, Clone, PartialEq)]
pub struct AuditRead {
    /// The request that read.
    pub request_id: RequestId,
    /// The door that received it.
    pub door: Door,
    /// Who read.
    pub identity: RecordedIdentity,
    /// The function.
    pub action: ReadAction,
    /// `asked.filter`: the filters and the range of the request, the cursor excluded.
    pub filter: Map<String, Value>,
    /// The request to explain and the security context, which only the sealed part of the record
    /// holds (DIS-8.1); `None` for a read of the audit log.
    pub sealed: Option<SealedContent>,
}

/// The identity of the caller as the audit log keeps it (AUD-3.1).
///
/// It is built only from a validated [`Identity`], and keeps the names of its attributes
/// without their values (AUD-1.4).
///
/// Its fields are public for the audit component, which writes them (AUD-1.5); they are built
/// only from an [`Identity`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct RecordedIdentity {
    /// The internal identifier of the issuer.
    pub issuer_id: String,
    /// The subject.
    pub subject: String,
    /// The kind of user.
    pub user_type: UserType,
    /// Who acts for the user, if anyone.
    pub actor: Option<String>,
    /// The `jti` of the token, if present.
    pub token_id: Option<String>,
    /// The names of the effective scopes.
    pub scopes: Vec<String>,
    /// The names of the roles.
    pub roles: Vec<String>,
    /// The names of the attributes, without their values (AUD-1.4).
    pub attribute_names: Vec<String>,
}

impl From<&Identity> for RecordedIdentity {
    fn from(identity: &Identity) -> Self {
        Self {
            issuer_id: identity.issuer_id.as_str().to_owned(),
            subject: identity.subject.as_str().to_owned(),
            user_type: identity.user_type,
            actor: identity.actor.clone(),
            token_id: identity.token_id.clone(),
            scopes: identity
                .scopes
                .iter()
                .map(|scope| scope.name().to_owned())
                .collect(),
            roles: identity.roles.iter().cloned().collect(),
            attribute_names: identity.attributes.keys().cloned().collect(),
        }
    }
}

/// What every record of one request carries.
#[derive(Debug, Clone, PartialEq)]
pub struct RequestContext {
    /// The request (REC-3.1).
    pub request_id: RequestId,
    /// The purpose of the function the door received (AUD-2.1a, AUD-2.2).
    pub purpose: Purpose,
    /// The door.
    pub door: Door,
    /// The lane, once it is known.
    pub lane: Option<Lane>,
    /// The caller, once the token is validated.
    pub identity: Option<RecordedIdentity>,
    /// The session, if the request belongs to one.
    pub session_id: Option<Uuid>,
}

/// What the request pinned (AUD-3.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned {
    /// The model.
    pub model: String,
    /// The `manifest_id` of the data publication.
    pub manifest_id: String,
    /// The reference time.
    pub reference_time: String,
    /// The time zone.
    pub time_zone: String,
}

/// The form of the question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Form {
    /// `query`.
    Query,
    /// `sql`.
    Sql,
}

/// What was asked (AUD-3.1, AUD-3.5): the metrics and dimensions by name, and the filters as
/// the compiler lists their comparisons, never by parsing the filter expression (PRI-5,
/// AUD-4.11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    /// The names of the metrics.
    pub metrics: Vec<String>,
    /// The names of the dimensions.
    pub dimensions: Vec<String>,
    /// The members of `asked.filters`, in order, masked where they read personal data
    /// (AUD-4.11, AUD-4.12).
    pub filters: Vec<AskedFilter>,
    /// The form of the question.
    pub form: Form,
}

/// The plan, by its hash: never the SQL or its parameters (AUD-3.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The `plan_hash`, which covers the SQL and its parameters.
    pub plan_hash: String,
    /// The `key` of the cache key.
    pub cache_key: String,
    /// The compiler that produced the plan, with its version.
    pub producer: String,
    /// The dialect.
    pub dialect: String,
    /// The data source.
    pub data_source: String,
}

/// The start of a request.
#[derive(Debug, Clone, PartialEq)]
pub struct RequestStart {
    /// The request.
    pub context: RequestContext,
    /// What was pinned.
    pub pinned: Option<Pinned>,
    /// What was asked.
    pub asked: Option<Asked>,
    /// The plan.
    pub plan: Option<Plan>,
    /// What the sealed part holds, encrypted when the record is written (AUD-3.2, AUD-5.2b);
    /// `None` when there is nothing to seal.
    pub sealed: Option<SealedContent>,
}

/// Who cancelled a cancelled request (REC-12.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CancelledBy {
    /// `client`.
    Client,
    /// `operator`.
    Operator,
    /// `limit`.
    Limit,
}

/// The status of an outcome (AUD-3.5): `outcome.code` is present exactly when it is not `ok`.
///
/// A code is a fixed text of Accipiter or a code of Menura, such as a compilation code
/// (REC-11.1).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Status {
    /// `ok`.
    Ok,
    /// `error`, with the exact code.
    Error {
        /// The exact code.
        code: Cow<'static, str>,
    },
    /// `cancelled`, with the code and who cancelled.
    Cancelled {
        /// The code.
        code: Cow<'static, str>,
        /// Who cancelled.
        by: CancelledBy,
    },
}

/// What a request delivered (AUD-3.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultSummary {
    /// The number of rows.
    pub rows: u64,
    /// The number of bytes.
    pub bytes: u64,
    /// Whether it came from the cache.
    pub cache: bool,
    /// The result fingerprint.
    pub result_fingerprint: String,
    /// The receipt identifier.
    pub receipt_id: String,
    /// Whether the execution was shared with another request.
    pub shared_execution: bool,
}

/// The end of a request that started.
#[derive(Debug, Clone, PartialEq)]
pub struct RequestEnd {
    /// The request.
    pub context: RequestContext,
    /// The status.
    pub status: Status,
    /// What was delivered, when something was.
    pub result: Option<ResultSummary>,
    /// The time of each stage, in milliseconds, by stage name.
    pub timings_ms: BTreeMap<String, u64>,
    /// The codes of the Menura warnings.
    pub warnings: Vec<String>,
}

/// The end record of a request to a session route (AUD-2.5): a `request` record with
/// `purpose = "query"`, whose `asked.action` is the `operationId` of the route.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionEnd {
    /// The request; its `session_id` is the session the answer describes, if any.
    pub context: RequestContext,
    /// The `operationId` of the route.
    pub action: &'static str,
    /// For a renewal, the `session_id` of the presented ticket.
    pub target: Option<String>,
    /// What the session the answer describes pins, if any.
    pub pinned: Option<Pinned>,
    /// The status, with the exact code of a rejection (SES-2.6, AUD-2.2).
    pub status: Status,
    /// The time of each stage, in milliseconds, by stage name (AUD-3.5).
    pub timings_ms: BTreeMap<String, u64>,
}

/// An administration action (AUD-3.5): what its start and end records carry.
#[derive(Debug, Clone, PartialEq)]
pub struct AdminAction {
    /// The request that carried the action, if any.
    pub request_id: Option<RequestId>,
    /// Who acted, once the token is validated.
    pub identity: Option<RecordedIdentity>,
    /// The action: the `operationId` of the route (AUD-3.5).
    pub action: String,
    /// Its target: the value of the path parameter of the route, absent for a route without
    /// one (AUD-3.5).
    pub target: Option<String>,
}

/// A `system` event other than the start-up (AUD-2.1, AUD-3.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SystemAction {
    /// `shutdown`.
    Shutdown,
    /// `publication_adopted`.
    PublicationAdopted,
    /// `publication_rejected`.
    PublicationRejected,
    /// `publication_withdrawn`.
    PublicationWithdrawn,
    /// `model_activated`.
    ModelActivated,
    /// `model_withdrawn`.
    ModelWithdrawn,
    /// `worker_lost`.
    WorkerLost,
    /// `repeat_mismatch`.
    RepeatMismatch,
    /// `seal_issued`.
    SealIssued,
}

/// A `system` event and its outcome.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SystemEvent {
    /// The event.
    pub action: SystemAction,
    /// The outcome.
    pub status: Status,
}
