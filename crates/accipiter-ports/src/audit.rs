//! The events the other crates hand the audit component, its failures and its waits (AUD-1.5,
//! AUD-2.1, AUD-6.3, AUD-6.6), and the clear content of the sealed part (AUD-3.2).
//!
//! `accipiter-audit` writes them; every other crate only builds them.

mod error;
mod event;
mod grouped;
mod sealed;
mod trail;
mod wait;

pub use error::AuditError;
pub use event::{
    AdminAction, Asked, AuditEvent, CancelledBy, Form, Pinned, Plan, RecordedIdentity,
    RequestContext, RequestEnd, RequestStart, ResultSummary, SessionEnd, Status, SystemAction,
    SystemEvent,
};
pub use grouped::{GroupedRejection, RejectionOrigin, SecurityRecord};
pub use sealed::{SealedContent, SecurityContext};
pub use trail::{AuditTrail, RecordPosition};
pub use wait::{AuditWait, SystemWait};
