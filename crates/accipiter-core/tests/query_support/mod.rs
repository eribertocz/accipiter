//! Test implementations of the interfaces of the data request path, and a harness that wires
//! them into a [`QueryPath`].

#![allow(
    dead_code,
    unused_imports,
    reason = "each test file uses a part of the helpers"
)]

mod doubles;
mod pacing;
mod registry;
mod sessions;

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::request::Request;
use accipiter_contracts::stage_one::{RequestSizeLimit, check_request};
use accipiter_core::{
    AccessToken, Components, DataComponents, EventSink, IdentityRecord, PresentedToken, QueryPath,
    Received, RequestPath, ResultItem, ResultStream, SeededRandomness, TestClock,
};
use accipiter_ports::{
    ActiveModel, ActiveModelState, AdoptedPublication, AuditEvent, CatalogDocuments, Identity,
    IssuerId, Lane, ManifestId, ModelVersion, PublicationState, Scope, Subject, UserType,
    UtcTimestamp,
};
use arrow::array::{Int64Array, RecordBatch};
use arrow::datatypes::{DataType, Field, Schema};
use tokio::runtime::Runtime;

pub use doubles::{
    Behavior, KEY_SET, PLAN_DOCUMENT, TestAudit, TestCompiler, TestExecutor, TestKept, TestLimits,
    TestModels, TestReceipts, TestStatuses, TestValidator,
};
pub use pacing::{Pace, TestProbe};
pub use registry::{RegistryCall, TestRegistry, entry, registered_version};
pub use sessions::{PRESENTED_ID, SESSION_ID, TestSessions};

/// 2027-01-15T08:00:00Z.
pub const RECEIVED_AT: i128 = 1_800_000_000_000_000_000;
pub const MANIFEST: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
pub const ORIGIN: IpAddr = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7));
pub const BUSINESS_TIME_ZONE: &str = "Europe/Madrid";

/// The identity sink of the first stages, which these tests do not read.
struct Ignored;

impl EventSink for Ignored {
    fn record(&self, _record: &IdentityRecord) {}
}

/// The first stages, with the test validator and a seeded randomness.
fn first_stages(clock: Arc<TestClock>) -> RequestPath {
    RequestPath::new(Components {
        clock,
        randomness: Arc::new(SeededRandomness::new(5)),
        validator: Arc::new(TestValidator),
        events: Arc::new(Ignored),
        development: None,
    })
}

/// [`RECEIVED_AT`] as an instant.
fn received_at() -> UtcTimestamp {
    UtcTimestamp::from_unix_nanoseconds(RECEIVED_AT)
}

/// A current-thread runtime with I/O and time.
fn runtime() -> Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

/// A query path wired with test implementations.
pub struct Harness {
    pub path: QueryPath,
    pub clock: Arc<TestClock>,
    pub limits: Arc<TestLimits>,
    pub models: Arc<TestModels>,
    pub registry: Arc<TestRegistry>,
    pub compiler: Arc<TestCompiler>,
    pub executor: Arc<TestExecutor>,
    pub receipts: Arc<TestReceipts>,
    pub audit: Arc<TestAudit>,
    pub kept: Arc<TestKept>,
    pub statuses: Arc<TestStatuses>,
    pub sessions: Arc<TestSessions>,
    pub probes: Vec<Arc<TestProbe>>,
    pub runtime: Runtime,
}

impl Harness {
    pub fn new() -> Self {
        Self::with_publication(PublicationState::Adopted(publication()))
    }

    pub fn with_publication(publication: PublicationState) -> Self {
        Self::wired(publication, Arc::new(TestStatuses::default()))
    }

    /// A replica whose statuses are `statuses`, which other replicas may share (OPS-1.3).
    pub fn with_statuses(statuses: Arc<TestStatuses>) -> Self {
        Self::wired(PublicationState::Adopted(publication()), statuses)
    }

    fn wired(publication: PublicationState, statuses: Arc<TestStatuses>) -> Self {
        let clock = Arc::new(TestClock::new(received_at()));
        let audit = Arc::new(TestAudit::default());
        let limits = Arc::new(TestLimits::default());
        let models = Arc::new(TestModels::new(ActiveModelState::Active(model('a'))));
        let registry = Arc::new(TestRegistry::new(Arc::clone(&audit)));
        let compiler = Arc::new(TestCompiler::default());
        let executor = Arc::new(TestExecutor::new(Arc::clone(&audit)));
        let receipts = Arc::new(TestReceipts::default());
        let kept = Arc::new(TestKept::default());
        let sessions = Arc::new(TestSessions::default());
        let probes: Vec<Arc<TestProbe>> = (0..4).map(|_| Arc::new(TestProbe::default())).collect();
        let path = QueryPath::new(
            Arc::new(first_stages(clock.clone())),
            DataComponents {
                clock: clock.clone(),
                limits: limits.clone(),
                models: models.clone(),
                registry: registry.clone(),
                publication: Arc::new(publication),
                compiler: compiler.clone(),
                executors: vec![executor.clone()],
                receipts: receipts.clone(),
                audit: audit.clone(),
                kept_receipts: kept.clone(),
                statuses: statuses.clone(),
                sessions: sessions.clone(),
                business_time_zone: BUSINESS_TIME_ZONE.to_owned(),
                readiness: probes.iter().map(|probe| probe.clone() as _).collect(),
            },
        );
        let harness = Self {
            path,
            clock,
            limits,
            models,
            registry,
            compiler,
            executor,
            receipts,
            audit,
            kept,
            statuses,
            sessions,
            probes,
            runtime: runtime(),
        };
        harness.attach_paces();
        harness
    }

    /// The test implementations move the test clock as they take their time (AUD-3.1).
    fn attach_paces(&self) {
        let paces = [
            &self.limits.pace,
            &self.models.1,
            &self.compiler.pace,
            &self.executor.pace,
            &self.receipts.pace,
        ];
        for pace in paces {
            pace.attach(self.clock.clone());
        }
    }

    pub fn receive(&self) -> Received {
        self.receive_at(Door::Api)
    }

    pub fn receive_at(&self, door: Door) -> Received {
        self.path.receive(door, Purpose::Query).unwrap()
    }

    /// Runs `body` of a request through the path and collects every item of its stream.
    pub fn run(
        &self,
        body: &str,
    ) -> (
        Received,
        Result<Vec<ResultItem>, Box<accipiter_contracts::documents::error::ErrorDocument>>,
    ) {
        let received = self.receive();
        let outcome = self.runtime.block_on(async {
            let stream = self
                .path
                .query(&received, &identity(), &request(body))
                .await?;
            Ok(drain(stream).await)
        });
        self.settle();
        (received, outcome)
    }

    /// Waits until the delivery of every started request recorded its end.
    pub fn settle(&self) {
        self.runtime.block_on(async {
            for _ in 0..2_000 {
                if self.audit.starts() == self.audit.ends_after_start() {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
        });
    }
}

pub async fn drain(mut stream: ResultStream) -> Vec<ResultItem> {
    let mut items = Vec::new();
    while let Some(item) = stream.next().await {
        items.push(item);
    }
    items
}

pub fn identity() -> Identity {
    Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new("alice".to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: BTreeSet::from([Scope::Query]),
        roles: BTreeSet::from(["analyst".to_owned()]),
        attributes: BTreeMap::from([("region".to_owned(), serde_json::json!("north"))]),
        actor: None,
        token_id: Some("token-7".to_owned()),
        expires_at: UtcTimestamp::from_unix_nanoseconds(RECEIVED_AT + 3_600_000_000_000),
    }
}

/// [`identity`] holding only `accipiter:admin`, the scope of the administration routes
/// (ADM-1.1).
pub fn administrator() -> Identity {
    Identity {
        scopes: BTreeSet::from([Scope::Admin]),
        ..identity()
    }
}

pub fn request(body: &str) -> Request {
    check_request(body.as_bytes(), RequestSizeLimit::DEFAULT).unwrap()
}

/// A request in the `query` form, with the members `extra` added.
pub fn query_body(extra: &str) -> String {
    format!(
        r#"{{"contract": "accipiter.request", "contract_version": "1.0.0",
            "query": {{"metrics": ["sales.n"]}}{extra}}}"#
    )
}

pub fn model(digit: char) -> ActiveModel {
    let version = ModelVersion::new(&digit.to_string().repeat(64)).unwrap();
    ActiveModel::new(
        version,
        UtcTimestamp::from_unix_nanoseconds(0),
        b"model".to_vec(),
    )
}

pub fn publication() -> AdoptedPublication {
    AdoptedPublication::new(
        ManifestId::new(MANIFEST).unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        CatalogDocuments::new(b"{}".to_vec(), b"{}".to_vec()),
    )
}

pub fn header(token: &str) -> PresentedToken {
    PresentedToken::Header {
        token: AccessToken::new(token.to_owned()),
        proof: None,
    }
}

/// A batch of the column `n`, a 64-bit integer that is not nullable.
pub fn batch(values: &[i64]) -> RecordBatch {
    let schema = Schema::new(vec![Field::new("n", DataType::Int64, false)]);
    RecordBatch::try_new(
        Arc::new(schema),
        vec![Arc::new(Int64Array::from(values.to_vec()))],
    )
    .unwrap()
}

pub fn batches(items: &[ResultItem]) -> Vec<&RecordBatch> {
    items
        .iter()
        .filter_map(|item| match item {
            ResultItem::Batch(batch) => Some(batch),
            _ => None,
        })
        .collect()
}

pub fn receipt(items: &[ResultItem]) -> Option<String> {
    items.iter().find_map(|item| match item {
        ResultItem::Receipt(receipt) => Some(receipt.as_str().to_owned()),
        _ => None,
    })
}

pub fn error_code(items: &[ResultItem]) -> Option<String> {
    items.iter().find_map(|item| match item {
        ResultItem::Error(error) => Some(error.code.as_str().to_owned()),
        _ => None,
    })
}

pub fn end_outcome(events: &[AuditEvent]) -> Option<&accipiter_ports::RequestEnd> {
    events.iter().find_map(|event| match event {
        AuditEvent::RequestEnd(end) => Some(end),
        _ => None,
    })
}
