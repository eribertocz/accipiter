//! Test implementations of the interfaces of the data request path, and a harness that wires
//! them into a [`QueryPath`].

#![allow(
    dead_code,
    unused_imports,
    reason = "each test file uses a part of the helpers"
)]

mod cache;
mod catalog;
mod compiler;
mod discover;
mod doubles;
mod executor;
mod history;
#[path = "../../../accipiter-door-api/tests/common/job_stores.rs"]
mod job_stores;
mod jobs;
mod kept;
mod limits;
mod pacing;
mod reading;
mod registry;
mod sessions;
mod spools;
mod usage;
pub mod value_search;

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use accipiter_contracts::Timestamp;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::request::Request;
use accipiter_contracts::stage_one::{RequestSizeLimit, check_request};
use accipiter_core::{
    AccessToken, Components, DataComponents, EventSink, IdentityRecord, PresentedToken, QueryPath,
    Received, RequestPath, ResultItem, ResultStream, SeededRandomness, TestClock,
};
use accipiter_ports::{
    ActiveModel, ActiveModelState, AdoptedPublication, AuditEvent, CatalogDocuments,
    CurrentPublication, Identity, IssuerId, Lane, ManifestId, ModelVersion, PinKind, PlanVersions,
    PublicationManifest, PublicationState, PublishedTable, Scope, Subject, TablePin, TableVersion,
    UserType, UtcTimestamp,
};
use arrow::array::{Int64Array, RecordBatch};
use arrow::datatypes::{DataType, Field, Schema};
use std::sync::Mutex;
use tokio::runtime::Runtime;

pub use cache::{TestCache, TestCacheAdministration};
pub use catalog::description;
pub use discover::{EXPLANATION, MATCHES_MAX, TestDiscover, VALUES_MAX};
pub use doubles::{
    KEY_SET, PLAN_DOCUMENT, TestAudit, TestCompiler, TestKept, TestModels, TestReceipts,
    TestStatuses, TestValidator,
};
pub use executor::{Behavior, TestExecutor};
pub use history::{Regenerated, TestAdoptions, TestHistory, TestVersions};
pub use job_stores::{JOBS, MemoryJobs, MemoryKeys, WITHIN};
#[allow(
    unused_imports,
    reason = "each test file uses only part of the shared helpers"
)]
pub use jobs::{cancel, ends, idle, replica, someone, status, waited};
pub use kept::{CHAIN, Kept, listed_pinned, pinned_model};
pub use limits::TestLimits;
pub use pacing::{Pace, TestProbe};
pub use reading::{Asked, TestReader};
pub use registry::{RegistryCall, TestRegistry, entry, registered_version};
pub use sessions::{
    PINNED_REFERENCE_TIME, PINNED_TIME_ZONE, PRESENTED_ID, PinCall, SESSION_ID, TestSessions,
};
pub use spools::{SharedSpools, TestSpools};
pub use usage::TestUsage;

/// 2027-01-15T08:00:00Z.
pub const RECEIVED_AT: i128 = 1_800_000_000_000_000_000;
pub const MANIFEST: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
/// The publication a ticket of [`TestSessions`] pins.
pub const PINNED_MANIFEST: &str = "00f067aa0ba902b7a3ce929d0e0e4736";
/// The publication adopted after [`MANIFEST`].
pub const NEWER_MANIFEST: &str = "5d0f1c2b3a4e5f60a3ce929d0e0e4736";
/// The `readable_until` of every test publication: 2027-01-22T08:00:00Z.
pub const READABLE_UNTIL: i128 = RECEIVED_AT + 7 * 86_400 * 1_000_000_000;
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
pub fn received_at() -> UtcTimestamp {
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
    pub path: Arc<QueryPath>,
    pub clock: Arc<TestClock>,
    pub limits: Arc<TestLimits>,
    pub models: Arc<TestModels>,
    pub registry: Arc<TestRegistry>,
    pub cache: Arc<TestCache>,
    pub administration: Arc<TestCacheAdministration>,
    pub compiler: Arc<TestCompiler>,
    pub discover: Arc<TestDiscover>,
    pub executor: Arc<TestExecutor>,
    pub receipts: Arc<TestReceipts>,
    pub audit: Arc<TestAudit>,
    pub reader: Arc<TestReader>,
    pub kept: Arc<TestKept>,
    pub statuses: Arc<TestStatuses>,
    pub sessions: Arc<TestSessions>,
    pub publication: Arc<TestPublication>,
    pub regeneration: Regenerated,
    pub probes: Vec<Arc<TestProbe>>,
    pub usage: Arc<TestUsage>,
    pub runtime: Runtime,
}

/// The publication offered, which a test replaces as an adoption would (SES-6.5).
pub struct TestPublication {
    pub state: Mutex<PublicationState>,
    /// Offered in place of `state` once `state` has been read once.
    pub next: Mutex<Option<AdoptedPublication>>,
    withdrawn: Mutex<Vec<ManifestId>>,
}

impl TestPublication {
    pub fn new(state: PublicationState) -> Self {
        Self {
            state: Mutex::new(state),
            next: Mutex::new(None),
            withdrawn: Mutex::default(),
        }
    }

    /// Mergus withdraws `manifest_id`.
    pub fn withdraw(&self, manifest_id: ManifestId) {
        self.withdrawn.lock().unwrap().push(manifest_id);
    }

    /// Offers `publication` from now on.
    pub fn adopt(&self, publication: AdoptedPublication) {
        *self.state.lock().unwrap() = PublicationState::Adopted(publication);
    }

    /// Offers `publication` once the publication offered now has been read once: an adoption
    /// in the middle of a request.
    pub fn adopt_after_next_read(&self, publication: AdoptedPublication) {
        *self.next.lock().unwrap() = Some(publication);
    }
}

impl CurrentPublication for TestPublication {
    fn current(&self) -> PublicationState {
        let mut state = self.state.lock().unwrap();
        let current = state.clone();
        if let Some(next) = self.next.lock().unwrap().take() {
            *state = PublicationState::Adopted(next);
        }
        current
    }

    fn is_withdrawn(&self, manifest_id: &ManifestId) -> bool {
        self.withdrawn.lock().unwrap().contains(manifest_id)
    }
}

/// The test implementations that write to the audit log `audit`, and the model they activate.
fn doubles(
    audit: &Arc<TestAudit>,
) -> (
    Arc<TestModels>,
    Arc<TestRegistry>,
    Arc<TestExecutor>,
    Arc<TestReader>,
) {
    (
        Arc::new(TestModels::new(ActiveModelState::Active(model('a')))),
        Arc::new(TestRegistry::new(Arc::clone(audit))),
        Arc::new(TestExecutor::new(Arc::clone(audit))),
        Arc::new(TestReader::new(Arc::clone(audit))),
    )
}

/// The test clock, and the test implementations that only keep what they are told.
fn observers() -> (
    Arc<TestClock>,
    Arc<TestAudit>,
    Arc<TestLimits>,
    Arc<TestUsage>,
) {
    (
        Arc::new(TestClock::new(received_at())),
        Arc::new(TestAudit::default()),
        Arc::new(TestLimits::default()),
        Arc::new(TestUsage::default()),
    )
}

/// The test implementations that hold no reference to the others.
fn parts() -> (
    Arc<TestCompiler>,
    Arc<TestReceipts>,
    Arc<TestKept>,
    Arc<TestSessions>,
) {
    (
        Arc::new(TestCompiler::default()),
        Arc::new(TestReceipts::default()),
        Arc::new(TestKept::default()),
        Arc::new(TestSessions::default()),
    )
}

/// The path of `components`, with `cache` and its administration.
fn path(
    clock: &Arc<TestClock>,
    components: DataComponents,
    cache: &Arc<TestCache>,
    audit: &Arc<TestAudit>,
) -> (QueryPath, Arc<TestCacheAdministration>) {
    let administration = Arc::new(TestCacheAdministration::new(audit.clone()));
    let first_stages = Arc::new(first_stages(clock.clone()));
    let path = QueryPath::new(first_stages, components)
        .with_cache(cache.clone())
        .with_cache_administration(administration.clone());
    (path, administration)
}

/// The test implementations that hold several interfaces each, the probes of readiness and the
/// result cache.
fn groups() -> (
    Regenerated,
    Arc<TestDiscover>,
    Vec<Arc<TestProbe>>,
    Arc<TestCache>,
) {
    let probes = (0..4).map(|_| Arc::new(TestProbe::default())).collect();
    (
        Regenerated::default(),
        Arc::default(),
        probes,
        Arc::default(),
    )
}

impl Harness {
    pub fn new() -> Self {
        Self::with_publication(PublicationState::Adopted(publication()))
    }

    pub fn with_publication(publication: PublicationState) -> Self {
        let publication = Arc::new(TestPublication::new(publication));
        Self::wired(publication, Arc::new(TestStatuses::default()))
    }

    /// A replica whose plans state the versions of their data, over a publication whose one table
    /// read has the version `t-1`: its results can be stored and shared.
    pub fn versioned() -> Self {
        let publication = publication_of(MANIFEST, vec![table("sales.orders", Some("t-1"))]);
        let harness = Self::with_publication(PublicationState::Adopted(publication));
        *harness.compiler.versions.lock().unwrap() = PlanVersions::Known {
            relations: Some(BTreeSet::new()),
        };
        harness
    }

    /// Starts `body` as [`identity`] and gives its stream, not read yet.
    pub fn start(&self, body: &str) -> ResultStream {
        let (received, body) = (self.receive(), request(body));
        let caller = identity();
        let started = self.path.query(&received, &caller, &body);
        self.runtime.block_on(started).unwrap()
    }

    /// A replica whose statuses are `statuses`, which other replicas may share (OPS-1.3).
    pub fn with_statuses(statuses: Arc<TestStatuses>) -> Self {
        let publication = PublicationState::Adopted(publication());
        Self::wired(Arc::new(TestPublication::new(publication)), statuses)
    }

    fn wired(publication: Arc<TestPublication>, statuses: Arc<TestStatuses>) -> Self {
        let (clock, audit, limits, usage) = observers();
        let (models, registry, executor, reader) = doubles(&audit);
        let (compiler, receipts, kept, sessions) = parts();
        let (regeneration, discover, probes, cache) = groups();
        let components = DataComponents {
            clock: clock.clone(),
            limits: limits.clone(),
            models: models.clone(),
            registry: registry.clone(),
            publication: publication.clone(),
            compiler: compiler.clone(),
            executors: vec![executor.clone()],
            receipts: receipts.clone(),
            audit: audit.clone(),
            audit_reader: reader.clone(),
            kept_receipts: kept.clone(),
            regeneration: regeneration.components(),
            statuses: statuses.clone(),
            sessions: sessions.clone(),
            business_time_zone: BUSINESS_TIME_ZONE.to_owned(),
            audit_retention_days: std::num::NonZeroU32::new(1825).unwrap(),
            discover: discover.components(),
            readiness: probes.iter().map(|probe| probe.clone() as _).collect(),
            usage: usage.clone(),
        };
        let (path, administration) = path(&clock, components, &cache, &audit);
        Self {
            path: Arc::new(path),
            clock,
            limits,
            models,
            registry,
            cache,
            administration,
            compiler,
            discover,
            executor,
            receipts,
            audit,
            reader,
            kept,
            statuses,
            sessions,
            publication,
            regeneration,
            probes,
            usage,
            runtime: runtime(),
        }
        .paced()
    }

    /// The harness, whose deliveries use the returned spools (LIM-7.1).
    pub fn with_spools(mut self) -> (Self, Arc<TestSpools>) {
        let spools = Arc::new(TestSpools::default());
        let shared = Arc::new(SharedSpools(spools.clone()));
        self = self.rewired(|path| path.with_spools(shared));
        (self, spools)
    }

    /// The harness, whose path is what `wire` makes of it.
    pub fn rewired(self, wire: impl FnOnce(QueryPath) -> QueryPath) -> Self {
        let path = Arc::into_inner(self.path).unwrap();
        Self {
            path: Arc::new(wire(path)),
            ..self
        }
    }

    /// The harness, whose test implementations move the test clock as they take their time
    /// (AUD-3.1).
    fn paced(self) -> Self {
        let paces = [
            &self.limits.pace,
            &self.models.1,
            &self.cache.pace,
            &self.compiler.pace,
            &self.executor.pace,
            &self.receipts.pace,
        ];
        for pace in paces {
            pace.attach(self.clock.clone());
        }
        self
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

    /// Waits until `holds`, at most two seconds.
    pub fn until(&self, holds: impl Fn() -> bool) {
        self.runtime.block_on(async {
            for _ in 0..2_000 {
                if holds() {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
            assert!(holds(), "it did not happen in time");
        });
    }

    /// Waits until the delivery of every started request recorded its end: a request that goes on,
    /// such as one that waits for its turn, makes the test fail.
    pub fn settle(&self) {
        self.until(|| self.audit.starts() <= self.audit.ends_after_start());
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

/// The publication offered by default, [`MANIFEST`], whose one table read, `sales.orders`, is a
/// live table.
pub fn publication() -> AdoptedPublication {
    publication_of(MANIFEST, vec![table("sales.orders", None)])
}

/// The publication of the manifest `id`, with the tables `tables`.
pub fn publication_of(id: &str, tables: Vec<PublishedTable>) -> AdoptedPublication {
    readable_until(id, tables, READABLE_UNTIL)
}

/// As [`publication_of`], readable until the instant `until` in nanoseconds.
pub fn readable_until(id: &str, tables: Vec<PublishedTable>, until: i128) -> AdoptedPublication {
    AdoptedPublication::new(
        ManifestId::new(id).unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        CatalogDocuments::new(b"{}".to_vec(), b"{}".to_vec()),
    )
    .with_manifest(PublicationManifest {
        published_at: Timestamp::try_from("2027-01-15T06:00:00Z".to_owned()).unwrap(),
        readable_until: UtcTimestamp::from_unix_nanoseconds(until),
        tables,
    })
}

/// The tables of [`PINNED_MANIFEST`]: `sales.orders`, which the plan reads, with the version
/// `t-5`, and a live table it does not read.
pub fn pinned_tables() -> Vec<PublishedTable> {
    vec![
        table("sales.orders", Some("t-5")),
        table("web.visits", None),
    ]
}

/// A healthy table of the logical name `name`, with the version `version` and the `physical`
/// Mergus gives such a table, or live without one.
pub fn table(name: &str, version: Option<&str>) -> PublishedTable {
    let kind = if version.is_some() {
        PinKind::DucklakeSnapshot
    } else {
        PinKind::Live
    };
    let live = PublishedTable::live(name.to_owned(), "test".to_owned(), "/data/test".to_owned());
    PublishedTable {
        physical: version.map_or_else(|| name.to_owned(), |_| format!("{name}__4f6c20f8")),
        pin: TablePin {
            kind,
            snapshot_id: None,
            version: TableVersion::from_manifest(version.is_none(), version.map(str::to_owned)),
        },
        ..live
    }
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
