//! Record, chain, seal and verify the audit log.
//!
//! In 0.3.0 the component records (AUD-1 to AUD-3, profile of AUD-3.5): the other crates hand
//! [`AuditLog`] events ([`AuditEvent`]), and it alone writes them to the durable place through
//! the storage interface of `accipiter-ports` (AUD-1.5, AUD-1.6). Each event becomes one
//! `accipiter.audit_record` document, chained to the previous one by its hash (AUD-6.2) and
//! written only if absent at `audit/<chain_id>/<seq>.json` (AUD-1.3). A call returns only once
//! the store confirms the record (AUD-1.1); while the store fails, every call answers
//! `ACC_AUD_UNAVAILABLE` and the component is not ready (AUD-1.2).
//!
//! An event carries names, identifiers and counts only: it has no field for a token, a ticket,
//! a credential, a key, the SQL or a value (AUD-1.4, AUD-3.3).

#![forbid(unsafe_code)]

mod chain;
mod error;
mod event;
mod log;
mod record;
mod time;

pub use error::AuditError;
pub use event::{
    AdminAction, Asked, AuditEvent, CancelledBy, Form, Pinned, Plan, RecordedIdentity,
    RequestContext, RequestEnd, RequestStart, ResultSummary, Status, SystemAction, SystemEvent,
};
pub use log::AuditLog;
