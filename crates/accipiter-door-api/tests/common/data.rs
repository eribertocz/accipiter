//! Test implementations of the components of the data request path, which the door reaches only
//! through the core: a compiler of one plan of the 64-bit integer column `n`, an executor whose
//! batches a test sets, a receipt component, an audit log, the kept receipts and the statuses of
//! the requests, in memory.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accipiter_contracts::{RequestId, SignedReceipt};
use accipiter_core::RequestStatus;
use accipiter_core::interfaces::{
    ActiveModel, ActiveModelState, ActiveModels, AuditError, AuditEvent, AuditTrail, ByteSize,
    ColumnMeaning, CompileFailure, CompileRequest, CompiledPlan, Compiler, ConcurrencySlot,
    CurrentPublication, Execution, ExecutionFailure, ExecutionLimits, Executor, FingerprintFailure,
    KeptReceipts, KeySetFailure, LimitRejection, LimitedUser, ModelRegistryError, ModelVersion,
    PlanDetail, PlanDocument, PlanFacts, PlanLimits, PlanParameter, PortFuture, PublicationState,
    ReceiptFacts, ReceiptFailure, ReceiptIssuer, ReceiptOwner, RecordPosition, RequestLimits,
    ResultColumn, ResultFingerprinter, StoreError,
};
use accipiter_core::interfaces::{
    AuditLink, InvalidReceipt, KeyStanding, ReceiptCheck, ValidReceipt, VerifyFailure, VerifyNotice,
};
use accipiter_core::interfaces::{
    CancelledBy, FoundStatus, Ownership, ReadinessProbe, RequestOwner, RequestStatuses,
};
use accipiter_core::{Clock, DataComponents, UtcTimestamp};
use arrow::array::{Array, Int64Array, RecordBatch};
use arrow::datatypes::{DataType, Field, Schema};

use super::sessions::{TestSessions, publication};

/// A batch of the column `n`.
pub fn batch(values: &[i64]) -> RecordBatch {
    let schema = Schema::new(vec![Field::new("n", DataType::Int64, false)]);
    RecordBatch::try_new(
        Arc::new(schema),
        vec![Arc::new(Int64Array::from(values.to_vec()))],
    )
    .unwrap()
}

/// What the test executor delivers.
#[derive(Debug, Clone)]
pub enum Behavior {
    /// These batches, then success.
    Rows(Vec<Vec<i64>>),
    /// `count` batches of `rows` rows each, valued 1, then success: 8 bytes a row.
    Many { count: usize, rows: usize },
    /// These batches, then this failure.
    Fail(Vec<Vec<i64>>, ExecutionFailure),
    /// `count` batches of `rows` rows each, then this failure.
    ManyThenFail {
        count: usize,
        rows: usize,
        failure: ExecutionFailure,
    },
    /// One batch, then it waits until it is cancelled.
    UntilCancelled,
}

/// The executor of the dialect `test`.
pub struct TestExecutor {
    pub behavior: Mutex<Behavior>,
    pub cancelled: AtomicBool,
    pub executions: AtomicUsize,
}

impl Executor for TestExecutor {
    fn serves(&self, dialect: &str, _data_source: &str) -> bool {
        dialect == "test"
    }

    fn engine_version(&self) -> &'static str {
        "1.0.0"
    }

    fn execute(
        &self,
        execution: &Execution<'_>,
        deliver: &mut dyn FnMut(RecordBatch),
    ) -> Result<(), ExecutionFailure> {
        self.executions.fetch_add(1, Ordering::SeqCst);
        let behavior = self.behavior.lock().unwrap().clone();
        let many = |count: usize, rows: usize, deliver: &mut dyn FnMut(RecordBatch)| {
            let values = vec![1; rows];
            for _ in 0..count {
                if execution.cancellation.is_cancelled() {
                    return Err(ExecutionFailure::Cancelled);
                }
                deliver(batch(&values));
            }
            Ok(())
        };
        match behavior {
            Behavior::Rows(batches) => {
                for values in &batches {
                    deliver(batch(values));
                }
                Ok(())
            }
            Behavior::Many { count, rows } => many(count, rows, deliver),
            Behavior::Fail(batches, failure) => {
                for values in &batches {
                    deliver(batch(values));
                }
                Err(failure)
            }
            Behavior::ManyThenFail {
                count,
                rows,
                failure,
            } => many(count, rows, deliver).and(Err(failure)),
            Behavior::UntilCancelled => {
                deliver(batch(&[1]));
                while !execution.cancellation.is_cancelled() {
                    std::thread::sleep(Duration::from_millis(1));
                }
                self.cancelled.store(true, Ordering::SeqCst);
                Err(ExecutionFailure::Cancelled)
            }
        }
    }
}

/// Limits that admit everything, with generous execution limits.
struct OpenLimits;

impl RequestLimits for OpenLimits {
    fn admit_rate(&self, _user: &LimitedUser) -> Result<(), LimitRejection> {
        Ok(())
    }

    fn admit_concurrent(&self, _user: &LimitedUser) -> Result<ConcurrencySlot, LimitRejection> {
        Ok(ConcurrencySlot::new(Box::new(|| {})))
    }

    fn execution_limits(&self, _user: &LimitedUser, _plan: PlanLimits) -> ExecutionLimits {
        ExecutionLimits::new(
            Duration::from_secs(60),
            u64::MAX,
            ByteSize::new(1 << 40),
            ByteSize::new(1 << 30),
            ByteSize::new(1 << 30),
        )
    }
}

/// How many times the model, the catalog and the compiler were used (IDN-1.2).
#[derive(Default)]
pub struct Reads {
    pub models: AtomicUsize,
    pub publications: AtomicUsize,
    pub compilations: AtomicUsize,
}

impl Reads {
    /// The model reads, the publication reads and the compilations.
    pub fn counts(&self) -> [usize; 3] {
        [&self.models, &self.publications, &self.compilations]
            .map(|count| count.load(Ordering::SeqCst))
    }
}

/// The active model, which a test can remove.
pub struct TestModels(pub Mutex<ActiveModelState>, pub Arc<Reads>);

impl ActiveModels for TestModels {
    fn active_model(&self) -> PortFuture<'_, Result<ActiveModelState, ModelRegistryError>> {
        self.1.models.fetch_add(1, Ordering::SeqCst);
        let state = self.0.lock().unwrap().clone();
        Box::pin(async move { Ok(state) })
    }
}

/// The adopted publication, whose reads are counted.
struct CountedPublication(PublicationState, Arc<Reads>);

impl CurrentPublication for CountedPublication {
    fn current(&self) -> PublicationState {
        self.1.publications.fetch_add(1, Ordering::SeqCst);
        self.0.clone()
    }
}

/// The one plan of the column `n`.
struct TestCompiler(Arc<Reads>);

impl Compiler for TestCompiler {
    fn compile(&self, _request: &CompileRequest<'_>) -> Result<CompiledPlan, CompileFailure> {
        self.0.compilations.fetch_add(1, Ordering::SeqCst);
        Ok(CompiledPlan {
            document: PlanDocument::new(b"{}".to_vec()),
            facts: PlanFacts {
                dialect: "test".to_owned(),
                data_source: "warehouse".to_owned(),
                result_schema: vec![ResultColumn {
                    name: "n".to_owned(),
                    logical_type: serde_json::json!({"kind": "integer", "bits": 64, "signed": true}),
                    nullable: false,
                }],
                limits: PlanLimits::default(),
                plan_hash: "a".repeat(64),
                cache_key: "b".repeat(64),
                producer: "compiler 1.0.0".to_owned(),
                warnings: Vec::new(),
                tables_read: BTreeSet::from(["sales.orders".to_owned()]),
                columns: vec![ColumnMeaning {
                    name: "n".to_owned(),
                    label: "Orders".to_owned(),
                    description: "Number of orders".to_owned(),
                }],
                metrics: vec!["sales.n".to_owned()],
                dimensions: Vec::new(),
            },
        })
    }

    fn producer(&self) -> Option<String> {
        Some("compiler 1.0.0".to_owned())
    }

    fn detail(&self, _plan: &PlanDocument) -> Result<PlanDetail, CompileFailure> {
        Ok(PlanDetail {
            sql: "SELECT count(*) AS n FROM sales.orders WHERE email = $1".to_owned(),
            parameters: vec![PlanParameter {
                position: 1,
                logical_type: serde_json::json!({"kind": "string"}),
            }],
            lineage: serde_json::json!([{"output": "n"}]),
            explanation: serde_json::json!([]),
            warnings: serde_json::json!([]),
        })
    }
}

/// An audit log in memory.
#[derive(Default)]
pub struct TestAudit(pub Mutex<Vec<AuditEvent>>);

impl TestAudit {
    pub fn events(&self) -> Vec<AuditEvent> {
        self.0.lock().unwrap().clone()
    }
}

impl AuditTrail for TestAudit {
    fn record<'a>(
        &'a self,
        event: &'a AuditEvent,
    ) -> PortFuture<'a, Result<RecordPosition, AuditError>> {
        let mut events = self.0.lock().unwrap();
        events.push(event.clone());
        let seq = NonZeroU64::new(u64::try_from(events.len()).unwrap()).unwrap();
        Box::pin(async move {
            Ok(RecordPosition {
                chain_id: "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b".to_owned(),
                seq,
                hash: format!("sha256:{}", "c".repeat(64)),
                recorded_at: UtcTimestamp::from_unix_nanoseconds(0),
            })
        })
    }
}

/// The count and the sum of the column `n`: a fingerprint independent of how the rows are cut
/// into batches.
struct SumFingerprint(u64, i64);

impl ResultFingerprinter for SumFingerprint {
    fn add(&mut self, batch: &RecordBatch) -> Result<(), FingerprintFailure> {
        let column = batch
            .column(0)
            .as_any()
            .downcast_ref::<Int64Array>()
            .ok_or(FingerprintFailure::ResultSchemaMismatch)?;
        self.0 += u64::try_from(column.len()).unwrap();
        self.1 += column.values().iter().sum::<i64>();
        Ok(())
    }

    fn finish(&self) -> String {
        format!("fp-{}-{}", self.0, self.1)
    }
}

/// The `kid` of the test receipt key.
pub const TEST_KID: &str = "test-receipt-key";

/// Signs a receipt that names the request and the fingerprint, and publishes [`TEST_KID`] once
/// it signed; a test can make the durable place of its keys unavailable.
#[derive(Default)]
pub struct TestReceipts {
    pub signed: AtomicBool,
    pub unavailable: AtomicBool,
    /// The payload of each kept receipt, by its compact form.
    pub payloads: Mutex<Vec<(String, serde_json::Map<String, serde_json::Value>)>>,
}

impl TestReceipts {
    /// The JWKS document of the test keys.
    pub fn document(&self) -> String {
        if self.signed.load(Ordering::SeqCst) {
            format!(r#"{{"keys":[{{"alg":"EdDSA","kid":"{TEST_KID}"}}]}}"#)
        } else {
            r#"{"keys":[]}"#.to_owned()
        }
    }
}

impl ReceiptIssuer for TestReceipts {
    fn fingerprinter(
        &self,
        _columns: &[ResultColumn],
    ) -> Result<Box<dyn ResultFingerprinter>, FingerprintFailure> {
        Ok(Box::new(SumFingerprint(0, 0)))
    }

    fn issue<'a>(
        &'a self,
        facts: &'a ReceiptFacts,
    ) -> PortFuture<'a, Result<SignedReceipt, ReceiptFailure>> {
        let receipt = format!("receipt.{}.{}", facts.request_id, facts.fingerprint);
        self.signed.store(true, Ordering::SeqCst);
        Box::pin(async move { Ok(SignedReceipt::try_from(receipt).unwrap()) })
    }

    fn key_set(&self) -> PortFuture<'_, Result<String, KeySetFailure>> {
        let outcome = if self.unavailable.load(Ordering::SeqCst) {
            Err(KeySetFailure::Storage(StoreError::Unavailable))
        } else {
            Ok(self.document())
        };
        Box::pin(async move { outcome })
    }

    /// `in-force.x.y` is valid and signed by a key in force, `revoked-later.x.y` by a key revoked
    /// after its delivery; any other three parts have a bad signature, and anything else is
    /// malformed.
    fn verify<'a>(
        &'a self,
        receipt: &'a str,
    ) -> PortFuture<'a, Result<ReceiptCheck, VerifyFailure>> {
        let valid = |standing| {
            ReceiptCheck::Valid(ValidReceipt {
                receipt_id: TEST_RECEIPT_ID.to_owned(),
                kid: TEST_KID.to_owned(),
                standing,
                audit_link: test_audit_link(),
                notices: vec![VerifyNotice::RepeatUnavailable],
            })
        };
        let outcome = match receipt.split('.').collect::<Vec<_>>().as_slice() {
            ["in-force", _, _] => Ok(valid(KeyStanding::InForce)),
            ["revoked-later", _, _] => Ok(valid(KeyStanding::RevokedLater)),
            [_, _, _] => Ok(ReceiptCheck::Invalid(InvalidReceipt::BadSignature)),
            _ => Err(VerifyFailure::Malformed),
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

/// The `receipt_id` of the receipts [`TestReceipts`] finds valid.
pub const TEST_RECEIPT_ID: &str = "0193a1b2-7c3d-7e4f-8a5b-6c7d8e9f0a1b";

/// The `audit_link` of the receipts [`TestReceipts`] finds valid.
pub fn test_audit_link() -> AuditLink {
    AuditLink {
        chain_id: "0193a1b0-1111-7222-8333-444455556666".to_owned(),
        seq: std::num::NonZeroU64::MIN,
        hash: format!("sha256:{}", "ab".repeat(32)),
    }
}

/// The kept receipts, in memory; a test can make the store unavailable.
#[derive(Default)]
pub struct MemoryReceipts {
    pub kept: Mutex<BTreeMap<RequestId, (ReceiptOwner, SignedReceipt)>>,
    pub unavailable: AtomicBool,
}

impl KeptReceipts for MemoryReceipts {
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
            kept.insert(request_id, (owner.clone(), receipt.clone()));
            Ok(())
        };
        Box::pin(async move { outcome })
    }

    fn find<'a>(
        &'a self,
        request_id: RequestId,
        owner: &'a ReceiptOwner,
    ) -> PortFuture<'a, Result<Option<SignedReceipt>, StoreError>> {
        let found = self
            .kept
            .lock()
            .unwrap()
            .get(&request_id)
            .filter(|(kept_owner, _)| kept_owner == owner)
            .map(|(_, receipt)| receipt.clone());
        Box::pin(async move { Ok(found) })
    }

    fn find_any(
        &self,
        request_id: RequestId,
    ) -> PortFuture<'_, Result<Option<SignedReceipt>, StoreError>> {
        let found = self
            .kept
            .lock()
            .unwrap()
            .get(&request_id)
            .map(|(_, receipt)| receipt.clone());
        Box::pin(async move { Ok(found) })
    }
}

/// The statuses of the requests and their cancellation marks, in memory.
#[derive(Default)]
pub struct MemoryStatuses {
    pub statuses: Mutex<BTreeMap<RequestId, (RequestOwner, RequestStatus)>>,
    pub marks: Mutex<BTreeMap<RequestId, CancelledBy>>,
}

impl MemoryStatuses {
    /// The identifier of a request that runs, if any.
    pub fn running(&self) -> Option<RequestId> {
        self.statuses
            .lock()
            .unwrap()
            .values()
            .find(|(_, status)| status.state.name() == "running")
            .map(|(_, status)| status.request_id)
    }
}

impl RequestStatuses for MemoryStatuses {
    fn write<'a>(
        &'a self,
        owner: &'a RequestOwner,
        status: &'a RequestStatus,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        let entry = (owner.clone(), status.clone());
        self.statuses
            .lock()
            .unwrap()
            .insert(status.request_id, entry);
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
            .get(&request_id)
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
        self.marks.lock().unwrap().entry(request_id).or_insert(by);
        Box::pin(async { Ok(()) })
    }

    fn cancellation_mark(
        &self,
        request_id: RequestId,
    ) -> PortFuture<'_, Result<Option<CancelledBy>, StoreError>> {
        let mark = self.marks.lock().unwrap().get(&request_id).copied();
        Box::pin(async move { Ok(mark) })
    }
}

/// The handles a test keeps on the components of the data request path.
pub struct Data {
    pub executor: Arc<TestExecutor>,
    pub models: Arc<TestModels>,
    pub registry: Arc<super::TestRegistry>,
    pub audit: Arc<TestAudit>,
    pub reader: Arc<super::reading::TestReader>,
    pub receipts: Arc<TestReceipts>,
    pub kept: Arc<MemoryReceipts>,
    pub statuses: Arc<MemoryStatuses>,
    pub dependency: Arc<TestDependency>,
    pub sessions: Arc<TestSessions>,
    pub reads: Arc<Reads>,
    pub history: Arc<super::history::TestHistory>,
}

/// The one dependency of readiness of the test door; a test can make it unavailable (API-9.2).
pub struct TestDependency(pub AtomicBool);

impl ReadinessProbe for TestDependency {
    fn is_available(&self) -> PortFuture<'_, bool> {
        let available = self.0.load(Ordering::SeqCst);
        Box::pin(async move { available })
    }
}

impl Data {
    /// The components, with an active model and an adopted publication, and their handles.
    pub fn new(clock: Arc<dyn Clock>) -> (DataComponents, Self) {
        let version = ModelVersion::new(&"a".repeat(64)).unwrap();
        let model = ActiveModel::new(
            version,
            UtcTimestamp::from_unix_nanoseconds(0),
            b"m".to_vec(),
        );
        let reads = Arc::new(Reads::default());
        let audit = Arc::new(TestAudit::default());
        let data = Self {
            executor: Arc::new(TestExecutor {
                behavior: Mutex::new(Behavior::Rows(vec![vec![1, 2], vec![3]])),
                cancelled: AtomicBool::new(false),
                executions: AtomicUsize::new(0),
            }),
            models: Arc::new(TestModels(
                Mutex::new(ActiveModelState::Active(model)),
                reads.clone(),
            )),
            registry: Arc::new(super::TestRegistry::default()),
            reader: Arc::new(super::reading::TestReader::new(Arc::clone(&audit))),
            audit,
            receipts: Arc::new(TestReceipts::default()),
            kept: Arc::new(MemoryReceipts::default()),
            statuses: Arc::new(MemoryStatuses::default()),
            dependency: Arc::new(TestDependency(AtomicBool::new(true))),
            sessions: Arc::new(TestSessions::default()),
            reads: reads.clone(),
            history: Arc::new(super::history::TestHistory::default()),
        };
        let publication = PublicationState::Adopted(publication());
        let components = DataComponents {
            clock,
            limits: Arc::new(OpenLimits),
            models: data.models.clone(),
            registry: data.registry.clone(),
            publication: Arc::new(CountedPublication(publication, reads.clone())),
            compiler: Arc::new(TestCompiler(reads)),
            executors: vec![data.executor.clone()],
            receipts: data.receipts.clone(),
            audit: data.audit.clone(),
            audit_reader: data.reader.clone(),
            kept_receipts: data.kept.clone(),
            regeneration: super::history::regeneration(&data.history),
            statuses: data.statuses.clone(),
            sessions: data.sessions.clone(),
            business_time_zone: "UTC".to_owned(),
            audit_retention_days: std::num::NonZeroU32::new(1825).unwrap(),
            readiness: vec![data.dependency.clone()],
        };
        (components, data)
    }

    /// Sets what the executor delivers.
    pub fn set(&self, behavior: Behavior) {
        *self.executor.behavior.lock().unwrap() = behavior;
    }
}
