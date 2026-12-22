//! A test implementation of the reader of the audit log, which notes how many records the audit
//! log held when each read reached it.

use std::sync::{Arc, Mutex};

use accipiter_contracts::RequestId;
use accipiter_ports::{
    AuditLink, AuditRange, AuditReadError, AuditReader, MinePage, MineRequest, PortFuture,
    SearchPage, SearchRequest, SessionRequests, UsageCounts, UsageDays, Verification,
};

use super::TestAudit;

/// What a read asked: the function and the user of "my queries".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    Search,
    Mine {
        issuer_id: String,
        subject: String,
    },
    Usage,
    Verify,
    Session {
        session_id: String,
        issuer_id: String,
        subject: String,
    },
}

pub struct TestReader {
    audit: Arc<TestAudit>,
    /// Each read, with the number of audit records written before it.
    pub reads: Mutex<Vec<(Asked, usize)>>,
    /// The requests of a session it answers, or `None` for an unavailable audit log.
    pub session_requests: Mutex<Option<Vec<RequestId>>>,
    /// The `request` start records kept, by request and position.
    pub kept_starts: Mutex<Vec<(String, AuditLink)>>,
}

impl TestReader {
    pub fn new(audit: Arc<TestAudit>) -> Self {
        Self {
            audit,
            reads: Mutex::new(Vec::new()),
            session_requests: Mutex::new(Some(Vec::new())),
            kept_starts: Mutex::new(Vec::new()),
        }
    }

    pub fn reads(&self) -> Vec<(Asked, usize)> {
        self.reads.lock().unwrap().clone()
    }

    fn note(&self, asked: Asked) {
        let recorded = self.audit.events().len();
        self.reads.lock().unwrap().push((asked, recorded));
    }
}

impl AuditReader for TestReader {
    fn search<'a>(
        &'a self,
        _request: &'a SearchRequest,
    ) -> PortFuture<'a, Result<SearchPage, AuditReadError>> {
        self.note(Asked::Search);
        Box::pin(async {
            Ok(SearchPage {
                records: Vec::new(),
                next_cursor: None,
            })
        })
    }

    fn mine<'a>(
        &'a self,
        request: &'a MineRequest,
    ) -> PortFuture<'a, Result<MinePage, AuditReadError>> {
        self.note(Asked::Mine {
            issuer_id: request.user.issuer_id.clone(),
            subject: request.user.subject.clone(),
        });
        Box::pin(async {
            Ok(MinePage {
                queries: Vec::new(),
                next_cursor: None,
            })
        })
    }

    fn usage<'a>(
        &'a self,
        _days: &'a UsageDays,
    ) -> PortFuture<'a, Result<UsageCounts, AuditReadError>> {
        self.note(Asked::Usage);
        Box::pin(async { Ok(UsageCounts::default()) })
    }

    fn session_requests<'a>(
        &'a self,
        requests: &'a SessionRequests,
    ) -> PortFuture<'a, Result<Vec<RequestId>, AuditReadError>> {
        self.note(Asked::Session {
            session_id: requests.session_id.clone(),
            issuer_id: requests.user.issuer_id.clone(),
            subject: requests.user.subject.clone(),
        });
        let listed = self.session_requests.lock().unwrap().clone();
        Box::pin(async move { listed.ok_or(AuditReadError::Unavailable) })
    }

    fn verify<'a>(
        &'a self,
        _range: &'a AuditRange,
    ) -> PortFuture<'a, Result<Verification, AuditReadError>> {
        self.note(Asked::Verify);
        Box::pin(async {
            Ok(Verification {
                discrepancy: None,
                open_chains: Vec::new(),
                timestamps: accipiter_core::TimestampReport::default(),
            })
        })
    }
    fn is_kept_start<'a>(
        &'a self,
        request_id: &'a str,
        link: &'a AuditLink,
    ) -> PortFuture<'a, Result<bool, AuditReadError>> {
        let kept = self
            .kept_starts
            .lock()
            .unwrap()
            .iter()
            .any(|(kept, position)| kept == request_id && position == link);
        Box::pin(async move { Ok(kept) })
    }
}
