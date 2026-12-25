//! The events the other crates hand the audit component, its failures and its waits (AUD-1.5,
//! AUD-2.1, AUD-6.3, AUD-6.6), and the clear content of the sealed part (AUD-3.2).
//!
//! `accipiter-audit` writes them; every other crate only builds them.

mod alarm;
mod discover;
mod error;
mod event;
mod filters;
mod grouped;
mod history;
mod issuers;
mod read_action;
mod reading;
mod sealed;
mod trail;
mod wait;

pub use alarm::{AlarmChange, AlarmEvent};
pub use discover::DiscoverEnd;
pub use error::AuditError;
pub use event::{
    AdminAction, Asked, AuditEvent, AuditRead, CancelledBy, Form, Pinned, Plan, RecordedIdentity,
    RecordedPurge, RequestContext, RequestEnd, RequestStart, ResultSummary, SessionEnd, Status,
    SystemAction, SystemEvent,
};
pub use filters::{AskedFilter, FilterValue};
pub use grouped::{GroupedRejection, RejectionOrigin, SecurityRecord};
pub use history::{KeptRequest, RequestHistory};
pub use issuers::{IssuerChange, IssuerChangeKind, ScopeChanges};
pub use read_action::ReadAction;
pub use reading::{
    AuditRange, AuditReadError, AuditReader, Discrepancy, DiscrepancyKind, MinePage, MineRequest,
    OutcomeStatus, PAGE_LIMIT_DEFAULT, PAGE_LIMIT_MAX, PageLimit, PageRequest, RecordedUser,
    SearchFilter, SearchPage, SearchRequest, SessionRequests, TimestampEntry, TimestampReport,
    USAGE_DAYS_MAX, UsageCounts, UsageDays, UsageEntry, UtcDay, Verification, parse_instant,
};
pub use sealed::{SealedContent, SecurityContext};
pub use trail::{AuditTrail, RecordPosition};
pub use wait::{AuditWait, SystemWait};
