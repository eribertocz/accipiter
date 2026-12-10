//! The events the other crates hand the audit component, and its failures (AUD-1.5, AUD-2.1).
//!
//! `accipiter-audit` writes them; every other crate only builds them.

mod error;
mod event;
mod trail;

pub use error::AuditError;
pub use event::{
    AdminAction, Asked, AuditEvent, CancelledBy, Form, Pinned, Plan, RecordedIdentity,
    RequestContext, RequestEnd, RequestStart, ResultSummary, SessionEnd, Status, SystemAction,
    SystemEvent,
};
pub use trail::{AuditTrail, RecordPosition};
