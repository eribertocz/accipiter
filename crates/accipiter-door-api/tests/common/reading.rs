//! A test implementation of the reader of the audit log: it pages a fixed list of records with
//! a cursor that is the index of the next one, and answers a verification the test sets.

use std::sync::{Arc, Mutex};

use accipiter_core::interfaces::{
    AuditLink, AuditRange, AuditReadError, AuditReader, MinePage, MineRequest, PortFuture,
    SearchPage, SearchRequest, UsageCounts, UsageDays, Verification,
};
use serde_json::{Map, Value};

use super::data::TestAudit;

pub struct TestReader {
    audit: Arc<TestAudit>,
    pub records: Mutex<Vec<Map<String, Value>>>,
    pub verification: Mutex<Verification>,
    /// The number of audit records written when each read reached the reader.
    pub recorded_before: Mutex<Vec<usize>>,
    /// The `request` start records kept, by request and position.
    pub kept_starts: Mutex<Vec<(String, AuditLink)>>,
}

impl TestReader {
    pub fn new(audit: Arc<TestAudit>) -> Self {
        Self {
            audit,
            records: Mutex::new(Vec::new()),
            verification: Mutex::new(Verification {
                discrepancy: None,
                open_chains: Vec::new(),
                timestamps: accipiter_core::TimestampReport::default(),
            }),
            recorded_before: Mutex::new(Vec::new()),
            kept_starts: Mutex::new(Vec::new()),
        }
    }

    fn note(&self) {
        let count = self.audit.events().len();
        self.recorded_before.lock().unwrap().push(count);
    }
}

impl AuditReader for TestReader {
    fn search<'a>(
        &'a self,
        request: &'a SearchRequest,
    ) -> PortFuture<'a, Result<SearchPage, AuditReadError>> {
        self.note();
        let records = self.records.lock().unwrap().clone();
        let start = match request.page.cursor.as_deref().map(str::parse::<usize>) {
            None => Ok(0),
            Some(Ok(start)) => Ok(start),
            Some(Err(_)) => Err(AuditReadError::SearchInvalid),
        };
        let page = start.map(|start| {
            let end = (start + request.page.limit.get()).min(records.len());
            SearchPage {
                records: records[start.min(end)..end].to_vec(),
                next_cursor: (end < records.len()).then(|| end.to_string()),
            }
        });
        Box::pin(async move { page })
    }

    fn mine<'a>(
        &'a self,
        _request: &'a MineRequest,
    ) -> PortFuture<'a, Result<MinePage, AuditReadError>> {
        self.note();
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
        self.note();
        Box::pin(async { Ok(UsageCounts::default()) })
    }

    fn verify<'a>(
        &'a self,
        _range: &'a AuditRange,
    ) -> PortFuture<'a, Result<Verification, AuditReadError>> {
        self.note();
        let verification = self.verification.lock().unwrap().clone();
        Box::pin(async move { Ok(verification) })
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
