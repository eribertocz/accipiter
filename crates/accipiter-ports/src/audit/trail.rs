//! The interface of the audit log, as the request path writes to it (AUD-1.1, AUD-1.5).

use std::num::NonZeroU64;

use super::{AuditError, AuditEvent};
use crate::PortFuture;

/// Where a confirmed record is in the audit log: what the receipt links to (RCP-2.9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordPosition {
    /// The `chain_id` of its chain.
    pub chain_id: String,
    /// Its sequence number.
    pub seq: NonZeroU64,
    /// Its hash, `sha256:` and 64 lower-case hexadecimal digits.
    pub hash: String,
}

/// The audit log.
pub trait AuditTrail: Send + Sync {
    /// Records `event` and answers once the store confirms it (AUD-1.1).
    ///
    /// # Errors
    ///
    /// [`AuditError::Unavailable`] when it is not confirmed (AUD-1.2).
    fn record<'a>(
        &'a self,
        event: &'a AuditEvent,
    ) -> PortFuture<'a, Result<RecordPosition, AuditError>>;
}
