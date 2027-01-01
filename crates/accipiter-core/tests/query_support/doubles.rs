//! Test implementations of every interface the data request path uses.

use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use accipiter_contracts::documents::request::RequestForm;
use accipiter_contracts::{RequestId, SignedReceipt, SignedSessionSummary};
use accipiter_core::{AccessToken, ProofContext, TokenValidator, ValidatedIdentity};
use accipiter_ports::{
    ActiveModelState, ActiveModels, AuditError, AuditEvent, AuditTrail, ColumnMeaning,
    CompileFailure, CompileRequest, CompiledPlan, Compiler, Execution, ExecutionFailure,
    ExecutionLimits, Executor, FingerprintFailure, IdentityRejection, KeptReceipts, KeySetFailure,
    ModelRegistryError, PlanDocument, PlanFacts, PortFuture, ReceiptFacts, ReceiptFailure,
    ReceiptIssuer, ReceiptOwner, RecordPosition, ResultColumn, ResultFingerprinter, StoreError,
    UtcTimestamp,
};
use accipiter_ports::{
    CancelledBy, FoundStatus, Ownership, RequestOwner, RequestState, RequestStatus,
    RequestStatuses, SessionSummaryFacts,
};
use accipiter_ports::{DroppedScope, GroupedRejection, Scope, SecurityEvent};
use accipiter_ports::{InvalidReceipt, ReceiptCheck, VerifyFailure};
use arrow::array::{Array, Int64Array, RecordBatch};
use arrow::datatypes::DataType;

pub use super::compiler::{Seen, TestCompiler};
use super::{Pace, administrator, batch, identity};

/// The plan document the compiler gives: its SQL must reach the executor unchanged.
pub const PLAN_DOCUMENT: &[u8] = br#"{"sql": "SELECT n FROM orders WHERE region = ?"}"#;

/// Accepts `valid`, and `admin` with `accipiter:admin`; rejects every other token by signature.
pub struct TestValidator;

impl TokenValidator for TestValidator {
    fn validate(
        &self,
        token: &AccessToken,
        _proof: Option<&ProofContext>,
        _now: UtcTimestamp,
    ) -> Result<ValidatedIdentity, IdentityRejection> {
        if token.expose() == "valid" {
            Ok(ValidatedIdentity {
                identity: identity(),
                events: Vec::new(),
            })
        } else if token.expose() == "ceiling" {
            Ok(ValidatedIdentity {
                identity: identity(),
                events: vec![
                    SecurityEvent::ScopeAboveCeiling(DroppedScope::Service(Scope::Admin)),
                    SecurityEvent::ScopeAboveCeiling(DroppedScope::Foreign),
                ],
            })
        } else if token.expose() == "admin" {
            Ok(ValidatedIdentity {
                identity: administrator(),
                events: Vec::new(),
            })
        } else {
            Err(IdentityRejection::SignatureInvalid)
        }
    }
}

/// The active model, which a test can change.
pub struct TestModels(pub Mutex<ActiveModelState>, pub Pace);

impl TestModels {
    pub fn new(state: ActiveModelState) -> Self {
        Self(Mutex::new(state), Pace::default())
    }
}

impl ActiveModels for TestModels {
    fn active_model(&self) -> PortFuture<'_, Result<ActiveModelState, ModelRegistryError>> {
        self.1.pass();
        let state = self.0.lock().unwrap().clone();
        Box::pin(async move { Ok(state) })
    }
}

/// An audit log in memory, which can be made unavailable.
#[derive(Default)]
pub struct TestAudit {
    pub events: Mutex<Vec<AuditEvent>>,
    pub unavailable: AtomicBool,
    /// Unavailable from the first end record of a started request on.
    pub unavailable_at_end: AtomicBool,
    /// The rejections counted per origin and minute (AUD-2.3).
    pub grouped: Mutex<Vec<GroupedRejection>>,
}

impl TestAudit {
    pub fn events(&self) -> Vec<AuditEvent> {
        self.events.lock().unwrap().clone()
    }

    pub fn starts(&self) -> usize {
        self.events()
            .iter()
            .filter(|event| matches!(event, AuditEvent::RequestStart(_)))
            .count()
    }

    /// Whether every attempt of the request `request_id` recorded its end.
    pub fn has_ended(&self, request_id: RequestId) -> bool {
        let (mut starts, mut ends) = (0, 0);
        for event in self.events() {
            match event {
                AuditEvent::RequestStart(start) if start.context.request_id == request_id => {
                    starts += 1;
                }
                AuditEvent::RequestEnd(end) if end.context.request_id == request_id => ends += 1,
                _ => {}
            }
        }
        ends > 0 && ends >= starts
    }

    /// The end records of started requests.
    pub fn ends_after_start(&self) -> usize {
        let events = self.events();
        let started: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                AuditEvent::RequestStart(start) => Some(start.context.request_id),
                _ => None,
            })
            .collect();
        let ended = events
            .iter()
            .filter(|event| match event {
                AuditEvent::RequestEnd(end) => started.contains(&end.context.request_id),
                _ => false,
            })
            .count();
        ended + usize::from(self.unavailable_at_end.load(Ordering::SeqCst))
    }
}

impl AuditTrail for TestAudit {
    fn record<'a>(
        &'a self,
        event: &'a AuditEvent,
    ) -> PortFuture<'a, Result<RecordPosition, AuditError>> {
        let refused = self.unavailable.load(Ordering::SeqCst)
            || (self.unavailable_at_end.load(Ordering::SeqCst)
                && matches!(event, AuditEvent::RequestEnd(_))
                && self.starts() > 0);
        let outcome = if refused {
            Err(AuditError::Unavailable)
        } else {
            let mut events = self.events.lock().unwrap();
            events.push(event.clone());
            Ok(RecordPosition {
                chain_id: "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b".to_owned(),
                seq: NonZeroU64::new(u64::try_from(events.len()).unwrap()).unwrap(),
                hash: format!("sha256:{}", "c".repeat(64)),
                recorded_at: UtcTimestamp::from_unix_nanoseconds(super::RECEIVED_AT),
            })
        };
        Box::pin(async move { outcome })
    }

    fn count_rejection<'a>(&'a self, rejection: &'a GroupedRejection) -> PortFuture<'a, ()> {
        self.grouped.lock().unwrap().push(rejection.clone());
        Box::pin(std::future::ready(()))
    }
}

/// A fingerprint of the column `n` that does not depend on the order of the rows: the count and
/// the sum.
struct SumFingerprint {
    rows: u64,
    sum: i64,
}

impl ResultFingerprinter for SumFingerprint {
    fn add(&mut self, batch: &RecordBatch) -> Result<(), FingerprintFailure> {
        let schema = batch.schema();
        if schema.field(0).data_type() == &DataType::Utf8 {
            self.rows += u64::try_from(batch.num_rows()).unwrap();
            return Ok(());
        }
        if schema.fields().len() != 1
            || schema.field(0).name() != "n"
            || schema.field(0).data_type() != &DataType::Int64
        {
            return Err(FingerprintFailure::ResultSchemaMismatch);
        }
        let column = batch
            .column(0)
            .as_any()
            .downcast_ref::<Int64Array>()
            .unwrap();
        self.rows += u64::try_from(column.len()).unwrap();
        self.sum += column.values().iter().sum::<i64>();
        Ok(())
    }

    fn finish(&self) -> String {
        format!("fp:{}:{}", self.rows, self.sum)
    }
}

/// The document of the receipt keys of [`TestReceipts`].
pub const KEY_SET: &str = r#"{"keys":[{"kid":"test-receipt-key"}]}"#;

/// Fingerprints the column `n` and signs a receipt that names the request and its fingerprint,
/// unless the key is unavailable; publishes [`KEY_SET`], unless its place is unavailable.
#[derive(Default)]
pub struct TestReceipts {
    pub key_unavailable: AtomicBool,
    pub keys_unavailable: AtomicBool,
    pub issued: Mutex<Vec<ReceiptFacts>>,
    pub summarized: Mutex<Vec<SessionSummaryFacts>>,
    pub pace: Pace,
    /// What [`ReceiptIssuer::verify`] finds of any receipt but `malformed`.
    pub check: Mutex<Option<ReceiptCheck>>,
    /// The payload of each kept receipt, by its compact form.
    pub payloads: Mutex<Vec<(String, serde_json::Map<String, serde_json::Value>)>>,
}

impl ReceiptIssuer for TestReceipts {
    fn fingerprinter(
        &self,
        columns: &[ResultColumn],
    ) -> Result<Box<dyn ResultFingerprinter>, FingerprintFailure> {
        if columns
            .iter()
            .any(|column| column.logical_type["kind"] == "unsupported")
        {
            return Err(FingerprintFailure::ResultSchemaMismatch);
        }
        Ok(Box::new(SumFingerprint { rows: 0, sum: 0 }))
    }

    fn issue<'a>(
        &'a self,
        facts: &'a ReceiptFacts,
    ) -> PortFuture<'a, Result<SignedReceipt, ReceiptFailure>> {
        self.pace.pass();
        let outcome = if self.key_unavailable.load(Ordering::SeqCst) {
            Err(ReceiptFailure::SigningUnavailable)
        } else {
            self.issued.lock().unwrap().push(facts.clone());
            Ok(SignedReceipt::try_from(format!(
                "receipt.{}.{}",
                facts.request_id, facts.fingerprint
            ))
            .unwrap())
        };
        Box::pin(async move { outcome })
    }

    fn summarize<'a>(
        &'a self,
        facts: &'a SessionSummaryFacts,
    ) -> PortFuture<'a, Result<SignedSessionSummary, ReceiptFailure>> {
        let outcome = if self.key_unavailable.load(Ordering::SeqCst) {
            Err(ReceiptFailure::SigningUnavailable)
        } else {
            self.summarized.lock().unwrap().push(facts.clone());
            let receipts: Vec<&str> = facts.receipts.iter().map(SignedReceipt::as_str).collect();
            Ok(SignedSessionSummary::try_from(format!(
                "summary.{}.{}",
                facts.session_id.as_str(),
                receipts.join(",")
            ))
            .unwrap())
        };
        Box::pin(async move { outcome })
    }

    fn key_set(&self) -> PortFuture<'_, Result<String, KeySetFailure>> {
        let outcome = if self.keys_unavailable.load(Ordering::SeqCst) {
            Err(KeySetFailure::Storage(StoreError::Unavailable))
        } else {
            Ok(KEY_SET.to_owned())
        };
        Box::pin(async move { outcome })
    }

    fn verify<'a>(
        &'a self,
        receipt: &'a str,
    ) -> PortFuture<'a, Result<ReceiptCheck, VerifyFailure>> {
        let outcome = match (receipt, self.check.lock().unwrap().clone()) {
            ("malformed", _) => Err(VerifyFailure::Malformed),
            (_, Some(check)) => Ok(check),
            (_, None) => Ok(ReceiptCheck::Invalid(InvalidReceipt::UnknownKey)),
        };
        Box::pin(async move { outcome })
    }

    fn payload(
        &self,
        receipt: &SignedReceipt,
    ) -> Option<serde_json::Map<String, serde_json::Value>> {
        self.payloads
            .lock()
            .unwrap()
            .iter()
            .find(|(kept, _)| kept == receipt.as_str())
            .map(|(_, payload)| payload.clone())
    }
}

/// The kept receipts, in memory; a test can make the store unavailable.
#[derive(Default)]
pub struct TestKept {
    pub kept: Mutex<Vec<(RequestId, ReceiptOwner, SignedReceipt)>>,
    pub unavailable: AtomicBool,
}

impl KeptReceipts for TestKept {
    fn keep<'a>(
        &'a self,
        request_id: RequestId,
        owner: &'a ReceiptOwner,
        receipt: &'a SignedReceipt,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        let outcome = if self.unavailable.load(Ordering::SeqCst) {
            Err(StoreError::Unavailable)
        } else {
            let mut kept = self.kept.lock().unwrap();
            if kept.iter().any(|(id, _, _)| *id == request_id) {
                // As the durable place, which writes a receipt only if absent.
                Err(StoreError::Unavailable)
            } else {
                kept.push((request_id, owner.clone(), receipt.clone()));
                Ok(())
            }
        };
        Box::pin(async move { outcome })
    }

    fn keep_again<'a>(
        &'a self,
        request_id: RequestId,
        owner: &'a ReceiptOwner,
        receipt: &'a SignedReceipt,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        if !self.unavailable.load(Ordering::SeqCst) {
            let is_other = |kept: &(RequestId, ReceiptOwner, SignedReceipt)| kept.0 != request_id;
            self.kept.lock().unwrap().retain(is_other);
        }
        self.keep(request_id, owner, receipt)
    }

    fn find<'a>(
        &'a self,
        request_id: RequestId,
        owner: &'a ReceiptOwner,
    ) -> PortFuture<'a, Result<Option<SignedReceipt>, StoreError>> {
        let outcome = if self.unavailable.load(Ordering::SeqCst) {
            Err(StoreError::Unavailable)
        } else {
            Ok(self
                .kept
                .lock()
                .unwrap()
                .iter()
                .find(|(id, kept_owner, _)| *id == request_id && kept_owner == owner)
                .map(|(_, _, receipt)| receipt.clone()))
        };
        Box::pin(async move { outcome })
    }

    fn find_any(
        &self,
        request_id: RequestId,
    ) -> PortFuture<'_, Result<Option<SignedReceipt>, StoreError>> {
        let outcome = if self.unavailable.load(Ordering::SeqCst) {
            Err(StoreError::Unavailable)
        } else {
            Ok(self
                .kept
                .lock()
                .unwrap()
                .iter()
                .find(|(id, _, _)| *id == request_id)
                .map(|(_, _, receipt)| receipt.clone()))
        };
        Box::pin(async move { outcome })
    }
}

/// The statuses and the cancellation marks of a durable store in memory, which several replicas
/// may share.
#[derive(Default)]
pub struct TestStatuses {
    pub statuses: Mutex<Vec<(RequestOwner, RequestStatus)>>,
    pub writes: Mutex<Vec<RequestStatus>>,
    pub marks: Mutex<Vec<(RequestId, CancelledBy)>>,
    /// Whether no status can be read.
    pub unreadable: AtomicBool,
    /// Whether no cancellation mark can be written.
    pub unmarkable: AtomicBool,
    /// Whether the write of a status that waits in the queue does not end while it is set.
    pub stuck: Arc<AtomicBool>,
}

impl TestStatuses {
    /// The status of `request_id`, whoever owns it.
    pub fn status(&self, request_id: RequestId) -> Option<RequestStatus> {
        self.statuses
            .lock()
            .unwrap()
            .iter()
            .find(|(_, status)| status.request_id == request_id)
            .map(|(_, status)| status.clone())
    }
}

impl RequestStatuses for TestStatuses {
    fn write<'a>(
        &'a self,
        owner: &'a RequestOwner,
        status: &'a RequestStatus,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        let mut statuses = self.statuses.lock().unwrap();
        statuses.retain(|(_, kept)| kept.request_id != status.request_id);
        statuses.push((owner.clone(), status.clone()));
        self.writes.lock().unwrap().push(status.clone());
        let waits = matches!(status.state, RequestState::Queued { .. });
        Box::pin(async move {
            while waits && self.stuck.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            Ok(())
        })
    }

    fn read<'a>(
        &'a self,
        request_id: RequestId,
        reader: &'a RequestOwner,
    ) -> PortFuture<'a, Result<Option<FoundStatus>, StoreError>> {
        if self.unreadable.load(Ordering::SeqCst) {
            return Box::pin(async { Err(StoreError::Unavailable) });
        }
        let found = self
            .statuses
            .lock()
            .unwrap()
            .iter()
            .find(|(_, status)| status.request_id == request_id)
            .map(|(owner, status)| FoundStatus {
                status: status.clone(),
                ownership: if owner == reader {
                    Ownership::Owner
                } else {
                    Ownership::Other
                },
            });
        Box::pin(async move { Ok(found) })
    }

    fn mark_cancelled(
        &self,
        request_id: RequestId,
        by: CancelledBy,
    ) -> PortFuture<'_, Result<(), StoreError>> {
        if self.unmarkable.load(Ordering::SeqCst) {
            return Box::pin(async { Err(StoreError::Unavailable) });
        }
        let mut marks = self.marks.lock().unwrap();
        if !marks.iter().any(|(id, _)| *id == request_id) {
            marks.push((request_id, by));
        }
        Box::pin(async { Ok(()) })
    }

    fn cancellation_mark(
        &self,
        request_id: RequestId,
    ) -> PortFuture<'_, Result<Option<CancelledBy>, StoreError>> {
        let mark = self
            .marks
            .lock()
            .unwrap()
            .iter()
            .find(|(id, _)| *id == request_id)
            .map(|(_, by)| *by);
        Box::pin(async move { Ok(mark) })
    }
}
