//! Reading the audit log through the core (AUD-8): the `audit_read` record of each read is
//! confirmed before the reader is called, so nothing is delivered without its record (AUD-2.4).

use accipiter_contracts::RequestId;
use accipiter_contracts::common::Door;
use accipiter_ports::{
    AuditEvent, AuditRange, AuditRead, AuditReadError, Identity, MinePage, MineRequest,
    PageRequest, ReadAction, RecordedIdentity, RecordedUser, SearchPage, SearchRequest,
    UsageCounts, UsageDays, Verification,
};
use serde_json::{Map, Value};

use super::QueryPath;

/// A read of the audit log, as a door read it from the request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuditReadRequest {
    /// Search (AUD-8.1a).
    Search(SearchRequest),
    /// "My queries" of the caller (AUD-8.2a).
    Mine(PageRequest),
    /// Usage statistics (AUD-8.5a).
    Usage(UsageDays),
    /// Verification (AUD-8.3a).
    Verify(AuditRange),
}

/// The answer of a read of the audit log.
#[derive(Debug, Clone, PartialEq)]
pub enum AuditReadAnswer {
    /// A page of records (AUD-8.1a).
    Search(SearchPage),
    /// A page of the caller's queries (AUD-8.2a).
    Mine(MinePage),
    /// Usage statistics (AUD-8.5a).
    Usage(UsageCounts),
    /// The verification (AUD-8.3a).
    Verify(Verification),
}

/// Who reads and through which request and door.
#[derive(Debug, Clone, Copy)]
pub struct AuditCaller<'a> {
    /// The request (REC-3.1).
    pub request_id: RequestId,
    /// The door that received it.
    pub door: Door,
    /// The validated caller, whose scopes the door already checked (IDN-6.6).
    pub identity: &'a Identity,
}

impl QueryPath {
    /// Reads the audit log for `reader` as `request` asks, after recording the read (AUD-2.4).
    /// "My queries" reads the queries of `reader`'s identity only (AUD-8.2).
    ///
    /// # Errors
    ///
    /// [`AuditReadError::Unavailable`] when the `audit_read` record is not confirmed or a place
    /// cannot be read; [`AuditReadError::SearchInvalid`] for a cursor the reader refuses.
    pub async fn read_audit(
        &self,
        reader: AuditCaller<'_>,
        request: AuditReadRequest,
    ) -> Result<AuditReadAnswer, AuditReadError> {
        let audit = &self.components.audit_reader;
        match request {
            AuditReadRequest::Search(search) => {
                self.record_read(reader, ReadAction::SearchAudit, search.asked_filter())
                    .await?;
                audit.search(&search).await.map(AuditReadAnswer::Search)
            }
            AuditReadRequest::Mine(page) => {
                let mine = MineRequest {
                    user: RecordedUser {
                        issuer_id: reader.identity.issuer_id.as_str().to_owned(),
                        subject: reader.identity.subject.as_str().to_owned(),
                    },
                    page,
                };
                self.record_read(reader, ReadAction::MyQueries, mine.asked_filter())
                    .await?;
                audit.mine(&mine).await.map(AuditReadAnswer::Mine)
            }
            AuditReadRequest::Usage(days) => {
                self.record_read(reader, ReadAction::Usage, days.asked_filter())
                    .await?;
                audit.usage(&days).await.map(AuditReadAnswer::Usage)
            }
            AuditReadRequest::Verify(range) => {
                self.record_read(reader, ReadAction::VerifyAudit, range.asked_filter())
                    .await?;
                audit.verify(&range).await.map(AuditReadAnswer::Verify)
            }
        }
    }

    /// Records the read of `reader` by `action` with `filter`, and waits for its confirmation
    /// (AUD-2.4, AUD-1.1).
    pub(super) async fn record_read(
        &self,
        reader: AuditCaller<'_>,
        action: ReadAction,
        filter: Map<String, Value>,
    ) -> Result<(), AuditReadError> {
        let event = AuditEvent::AuditRead(AuditRead {
            request_id: reader.request_id,
            door: reader.door,
            identity: RecordedIdentity::from(reader.identity),
            action,
            filter,
            sealed: None,
        });
        self.components
            .audit
            .record(&event)
            .await
            .map(|_| ())
            .map_err(|_| AuditReadError::Unavailable)
    }
}
