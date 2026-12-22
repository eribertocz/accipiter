//! The summary of a session (RCP-6.8, RCP-6.8a): once the session component accepted the
//! ticket, the core finds the requests of the session in the audit log, reads the receipts kept
//! of them, and has the receipt component sign the summary.
//!
//! The requests are those whose `request` start record carries the `session_id` of the ticket
//! and the caller's `issuer_id` and `subject`; a request without a kept receipt, or whose start
//! record expired with its receipt (RCP-5.1a), is not covered.

use accipiter_contracts::SignedSessionSummary;
use accipiter_contracts::codes::ErrorCode;
use accipiter_ports::{
    AuditReadError, Identity, ReceiptFailure, ReceiptOwner, RecordedUser, SessionRecord,
    SessionRequests, SessionSummaryFacts, StoreError,
};

use super::QueryPath;

impl QueryPath {
    /// The signed summary of the session of `record`, for its owner `identity` (RCP-6.8a).
    ///
    /// # Errors
    ///
    /// The code of the audit log, the durable place or the receipt component that failed.
    pub(super) async fn session_summary(
        &self,
        identity: &Identity,
        record: &SessionRecord,
    ) -> Result<SignedSessionSummary, ErrorCode> {
        let requests = SessionRequests {
            session_id: record.session_id.as_str().to_owned(),
            user: RecordedUser {
                issuer_id: identity.issuer_id.as_str().to_owned(),
                subject: identity.subject.as_str().to_owned(),
            },
        };
        let request_ids = self
            .components
            .audit_reader
            .session_requests(&requests)
            .await
            .map_err(AuditReadError::code)?;
        let owner = ReceiptOwner::of(identity);
        let mut receipts = Vec::with_capacity(request_ids.len());
        for request_id in request_ids {
            let kept = self.components.kept_receipts.find(request_id, &owner).await;
            receipts.extend(kept.map_err(StoreError::code)?);
        }
        let facts = SessionSummaryFacts {
            session_id: record.session_id.clone(),
            pinned: record.pinned.clone(),
            receipts,
        };
        self.components
            .receipts
            .summarize(&facts)
            .await
            .map_err(ReceiptFailure::code)
    }
}
