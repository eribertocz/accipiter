//! The interface of the audit log, as the request path writes to it (AUD-1.1, AUD-1.5).

use std::num::NonZeroU64;

use super::{AuditError, AuditEvent, GroupedRejection};
use crate::{PortFuture, UtcTimestamp};

/// Where a confirmed record is in the audit log: what the receipt links to (RCP-2.9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordPosition {
    /// The `chain_id` of its chain.
    pub chain_id: String,
    /// Its sequence number.
    pub seq: NonZeroU64,
    /// Its hash, `sha256:` and 64 lower-case hexadecimal digits.
    pub hash: String,
    /// The instant it holds, by the clock of the audit log: the start of its period is
    /// 00:00:00Z of that UTC day (RCP-2.8, decision 0101).
    pub recorded_at: UtcTimestamp,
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

    /// Counts `rejection` in the record of its origin, code and UTC minute, written once that
    /// minute ends (AUD-2.3). Nothing waits for that record: the request is already refused.
    ///
    /// By default it records the rejection alone, as an end record with its exact code
    /// (AUD-2.2), for an audit trail that does not group.
    fn count_rejection<'a>(&'a self, rejection: &'a GroupedRejection) -> PortFuture<'a, ()> {
        Box::pin(async move {
            let event = AuditEvent::Rejection {
                context: rejection.context.clone(),
                code: rejection.code,
            };
            let _ = self.record(&event).await;
        })
    }
}
