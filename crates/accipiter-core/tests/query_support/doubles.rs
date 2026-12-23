//! Test implementations of every interface the data request path uses.

use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use accipiter_contracts::documents::request::RequestForm;
use accipiter_contracts::{RequestId, SignedReceipt, SignedSessionSummary};
use accipiter_core::{AccessToken, ProofContext, TokenValidator, ValidatedIdentity};
use accipiter_ports::{
    ActiveModelState, ActiveModels, AuditError, AuditEvent, AuditTrail, ByteSize, ColumnMeaning,
    CompileFailure, CompileRequest, CompiledPlan, Compiler, ConcurrencySlot, Execution,
    ExecutionFailure, ExecutionLimits, Executor, FingerprintFailure, IdentityRejection,
    KeptReceipts, KeySetFailure, LimitRejection, LimitedUser, ModelRegistryError, PlanDocument,
    PlanFacts, PlanLimits, PortFuture, ReceiptFacts, ReceiptFailure, ReceiptIssuer, ReceiptOwner,
    RecordPosition, RequestLimits, ResultColumn, ResultFingerprinter, StoreError, UtcTimestamp,
};
use accipiter_ports::{
    CancelledBy, FoundStatus, Ownership, RequestOwner, RequestStatus, RequestStatuses,
    SessionSummaryFacts,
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

/// Limits of a lane of 10 seconds and 100 rows; a rejection can be set.
#[derive(Default)]
pub struct TestLimits {
    pub refusal: Mutex<Option<LimitRejection>>,
    pub admitted: AtomicU32,
    pub released: Arc<AtomicU32>,
    pub max_result_bytes: Mutex<Option<u64>>,
    /// The maximum of rows of the lane, in place of 100.
    pub max_rows: Mutex<Option<u64>>,
    pub pace: Pace,
}

impl RequestLimits for TestLimits {
    fn admit_rate(&self, _user: &LimitedUser) -> Result<(), LimitRejection> {
        self.pace.pass();
        self.admitted.fetch_add(1, Ordering::SeqCst);
        self.refusal.lock().unwrap().map_or(Ok(()), Err)
    }

    fn admit_concurrent(&self, _user: &LimitedUser) -> Result<ConcurrencySlot, LimitRejection> {
        let released = Arc::clone(&self.released);
        Ok(ConcurrencySlot::new(Box::new(move || {
            released.fetch_add(1, Ordering::SeqCst);
        })))
    }

    fn execution_limits(&self, _user: &LimitedUser, plan: PlanLimits) -> ExecutionLimits {
        let lane_timeout = Duration::from_secs(10);
        let lane_rows = self.max_rows.lock().unwrap().unwrap_or(100);
        let bytes = self.max_result_bytes.lock().unwrap().unwrap_or(1 << 30);
        ExecutionLimits::new(
            plan.timeout
                .map_or(lane_timeout, |timeout| timeout.min(lane_timeout)),
            plan.max_rows.map_or(lane_rows, |rows| rows.min(lane_rows)),
            ByteSize::new(bytes),
            ByteSize::new(1 << 30),
            ByteSize::new(1 << 30),
        )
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

/// What the test executor does.
#[derive(Debug, Clone)]
pub enum Behavior {
    /// Delivers these batches, then succeeds.
    Rows(Vec<Vec<i64>>),
    /// Delivers these batches, then fails.
    Fail(Vec<Vec<i64>>, ExecutionFailure),
    /// Delivers one batch, then waits until it is cancelled.
    UntilCancelled,
    /// Delivers the first batches, waits until its gate opens or it is cancelled, then delivers
    /// the others and ends as the failure says, if any.
    Gated(Vec<Vec<i64>>, Vec<Vec<i64>>, Option<ExecutionFailure>),
    /// Panics: an unexpected failure (ERR-1.9).
    Panic,
}

/// An executor of the dialect `test` over `warehouse`.
pub struct TestExecutor {
    audit: Arc<TestAudit>,
    pub behavior: Mutex<Behavior>,
    /// Behaviors taken one per execution, before `behavior`.
    pub sequence: Mutex<std::collections::VecDeque<Behavior>>,
    /// The `manifest_id` of the publication of each execution.
    pub manifests: Mutex<Vec<String>>,
    pub documents: Mutex<Vec<Vec<u8>>>,
    pub limits: Mutex<Vec<ExecutionLimits>>,
    pub started_before_execution: AtomicBool,
    pub cancelled: AtomicBool,
    /// Whether the executions of [`Behavior::Gated`] go on.
    pub gate: AtomicBool,
    pub pace: Pace,
}

impl TestExecutor {
    pub fn new(audit: Arc<TestAudit>) -> Self {
        Self {
            audit,
            behavior: Mutex::new(Behavior::Rows(vec![vec![1, 2], vec![3]])),
            sequence: Mutex::new(std::collections::VecDeque::new()),
            manifests: Mutex::new(Vec::new()),
            documents: Mutex::new(Vec::new()),
            limits: Mutex::new(Vec::new()),
            started_before_execution: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            gate: AtomicBool::new(false),
            pace: Pace::default(),
        }
    }

    pub fn set(&self, behavior: Behavior) {
        *self.behavior.lock().unwrap() = behavior;
    }

    /// Lets the executions of [`Behavior::Gated`] go on.
    pub fn open_gate(&self) {
        self.gate.store(true, Ordering::SeqCst);
    }

    /// Waits for the gate: whether the execution was not cancelled meanwhile.
    fn pass_gate(&self, execution: &Execution<'_>) -> bool {
        // At most five seconds, so that a test that failed ends.
        for _ in 0..5_000 {
            if self.gate.load(Ordering::SeqCst) {
                return true;
            }
            if execution.cancellation.is_cancelled() {
                self.cancelled.store(true, Ordering::SeqCst);
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        false
    }

    pub fn executions(&self) -> usize {
        self.documents.lock().unwrap().len()
    }
}

impl Executor for TestExecutor {
    fn serves(&self, dialect: &str, data_source: &str) -> bool {
        dialect == "test" && data_source == "warehouse"
    }

    fn engine_version(&self) -> &'static str {
        "1.0.0"
    }

    fn execute(
        &self,
        execution: &Execution<'_>,
        deliver: &mut dyn FnMut(RecordBatch),
    ) -> Result<(), ExecutionFailure> {
        self.pace.pass();
        self.started_before_execution
            .store(self.audit.starts() > 0, Ordering::SeqCst);
        let (document, manifest) = (execution.plan.document.bytes(), execution.publication);
        self.documents.lock().unwrap().push(document.to_vec());
        self.limits.lock().unwrap().push(*execution.limits);
        let manifest = manifest.manifest_id().as_str().to_owned();
        self.manifests.lock().unwrap().push(manifest);
        let next = self.sequence.lock().unwrap().pop_front();
        let behavior = next.unwrap_or_else(|| self.behavior.lock().unwrap().clone());
        match behavior {
            Behavior::Rows(rows) => {
                for values in &rows {
                    deliver(batch(values));
                }
                Ok(())
            }
            Behavior::Fail(rows, failure) => {
                for values in &rows {
                    deliver(batch(values));
                }
                Err(failure)
            }
            Behavior::UntilCancelled => {
                deliver(batch(&[1]));
                while !execution.cancellation.is_cancelled() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                self.cancelled.store(true, Ordering::SeqCst);
                Err(ExecutionFailure::Cancelled)
            }
            Behavior::Gated(before, after, failure) => {
                for values in &before {
                    deliver(batch(values));
                }
                if !self.pass_gate(execution) {
                    return Err(ExecutionFailure::Cancelled);
                }
                for values in &after {
                    deliver(batch(values));
                }
                failure.map_or(Ok(()), Err)
            }
            Behavior::Panic => panic!("disk /var/lib/accipiter/x.db is corrupt"),
        }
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
            let entry = (request_id, owner.clone(), receipt.clone());
            self.kept.lock().unwrap().push(entry);
            Ok(())
        };
        Box::pin(async move { outcome })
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
        Box::pin(async { Ok(()) })
    }

    fn read<'a>(
        &'a self,
        request_id: RequestId,
        reader: &'a RequestOwner,
    ) -> PortFuture<'a, Result<Option<FoundStatus>, StoreError>> {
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
