//! A session pinned on a `DuckLake` publication, end to end over the real components wired by
//! hand: the session component with its tickets and the list of adoptions in a local durable
//! place, the model registry and the compiler of `accipiter-semantic`, the `DuckDB` worker
//! processes, the audit log and the receipt component (REC-5.1, REC-5.2, SES-1.3, SES-7.4,
//! EXD-4.4, EXD-4.8, RCP-2.1, RCP-2.3, RCP-2.4, RCP-2.8), and the signed summary of the session
//! over the receipts kept (RCP-6.8a, TST-2.9).
//!
//! A `DuckLake` catalog holds the data of the Menura conformance model `cat-state-valid-001` at
//! the commit of TEC-3 (TST-3.5). Its first snapshot is published and adopted, a session is
//! opened, then a later snapshot is published and adopted: the ticket still reads the first one,
//! and a request without a ticket reads the later one. Each manifest is derived from the example
//! Mergus publishes, with the `DuckLake` tables of the test; the catalog state of each
//! publication is the model's, with one version per relation, the `data_token` of its table, so
//! that the version guarantee of the plan holds (EXD-4.6). Without the upstream data or the
//! worker binary, the test prints one skip line, or fails when `CI` is set.

#![cfg(test)]
mod discover_support;
mod session_pin_support;

#[path = "session_pin_support/summary.rs"]
mod summary;
mod unwatched_support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accipiter_audit::{AuditLog, MasterKey, Sealing};
use accipiter_contracts::SessionTicket;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::documents::session::OpenSessionBody;
use accipiter_contracts::stage_one::{RequestSizeLimit, check_request};
use accipiter_core::interfaces::{CurrentPublication, SessionOperation, SessionReply};
use accipiter_core::{AuditCaller, Components, DataComponents, QueryPath, RequestPath, ResultItem};
use accipiter_executor_duckdb::fixtures::write_ducklake;
use accipiter_executor_duckdb::{
    LaneResources, PoolDeclaration, PoolExecutor, Recycling, WorkerPool,
};
use accipiter_ports::{
    Administrator, Clock, DiscoverSettings, IssuerId, ManifestId, ModelRegistry, ModelVersions,
    ObjectKey, ReadOnlyStore, StoreError, Subject, SystemClock, SystemRandomness,
};
use accipiter_receipt::{ReceiptComponent, ReceiptKey, ReceiptSigner};
use accipiter_semantic::{DurableModelRegistry, SecondApprover};
use accipiter_session::{
    AdoptionList, MergusEnvironment, Publications, SessionService, SessionServices,
    SessionSettings, SessionTickets, TicketKey, TicketSettings, read_manifest,
};
use accipiter_storage::OwnerDigestKey;
use accipiter_storage::places::{Place, Places, WorkPlace};
use accipiter_storage::receipts::DurableReceipts;
use accipiter_storage::requests::DurableRequestStatuses;
use serde_json::{Value, json};
use session_pin_support::{
    Compatible, Directories, Ignored, NoKeys, NoTokens, Zones, analyst, block_on, limits,
    new_directory, places, regeneration, total,
};

/// The Menura commit of TEC-3.
const MENURA_COMMIT: &str = "04a916933bbbce2856a49359893b8e0d786353f8";
/// The Mergus commit of TST-3.5.
const MERGUS_COMMIT: &str = "9989f3944adb52786f3e6400269cd0a18324c770";
/// The conformance model of the test.
const MODEL: &str = "cat-state-valid-001";
/// The data source of the plans of the model, the database the `DuckLake` catalog is attached
/// as (EXD-4.1).
const DATA_SOURCE: &str = "conformance:catalog";
/// The Mergus environment of the test.
const ENVIRONMENT: &str = "prod";
/// The first publication and the later one.
const FIRST: &str = "1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a";
const LATER: &str = "2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b2b";
/// The Ed25519 private key of RFC 8410, section 10.3, in PKCS#8 DER: the receipt key.
const RECEIPT_KEY: [u8; 48] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
    0xd4, 0xee, 0x72, 0xdb, 0xf9, 0x13, 0x58, 0x4a, 0xd5, 0xb6, 0xd8, 0xf1, 0xf7, 0x69, 0xf8, 0xad,
    0x3a, 0xfe, 0x7c, 0x28, 0xcb, 0xf1, 0xd4, 0xfb, 0xe0, 0x97, 0xa8, 0x8f, 0x44, 0x75, 0x58, 0x42,
];
/// An invented Ed25519 private key in PKCS#8 DER, another than the receipt key: the ticket key
/// (SES-2.3).
const TICKET_KEY: [u8; 48] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
    0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33,
    0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33, 0x33,
];
/// The question: the total amount of the orders, without a reference time of its own.
const QUESTION: &str = r#"{"contract": "accipiter.request", "contract_version": "1.0.0",
    "query": {"metrics": [{"metric": "total_amount", "alias": "total_amount"}]}SESSION}"#;

/// Present only outside CI; in CI a missing input fails.
fn present(path: PathBuf, what: &str) -> Option<PathBuf> {
    if path.exists() {
        return Some(path);
    }
    assert!(std::env::var_os("CI").is_none(), "{what} is absent");
    println!("skip: {what} is absent");
    None
}

/// The upstream inputs: the conformance model and the example manifest of Mergus.
fn upstream() -> Option<(PathBuf, PathBuf)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/upstream");
    let model = present(
        root.join("menura")
            .join(MENURA_COMMIT)
            .join("conformance/models")
            .join(MODEL),
        "the Menura conformance model (run `just upstream`)",
    )?;
    let example = present(
        root.join("mergus")
            .join(MERGUS_COMMIT)
            .join("schemas/mergus_manifest/v1/valid/first_manifest.json"),
        "the Mergus example manifest (run `just upstream`)",
    )?;
    Some((model, example))
}

/// The worker binary, built with the workspace in the profile directory that holds this test.
fn worker_program() -> Option<PathBuf> {
    let name = format!("accipiter-worker{}", std::env::consts::EXE_SUFFIX);
    let test = std::env::current_exe().ok()?;
    let binary = test
        .ancestors()
        .map(|directory| directory.join(&name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| PathBuf::from(&name));
    present(binary, "the accipiter-worker binary (build the workspace)")
}

/// The Mergus catalog of the test, in memory: what Mergus publishes, read only by Accipiter.
#[derive(Clone, Default)]
struct MemoryCatalog(Arc<Mutex<BTreeMap<String, Vec<u8>>>>);

impl MemoryCatalog {
    fn put(&self, key: &str, bytes: Vec<u8>) {
        self.0.lock().unwrap().insert(key.to_owned(), bytes);
    }
}

impl ReadOnlyStore for MemoryCatalog {
    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl std::future::Future<Output = Result<Option<Vec<u8>>, StoreError>> + Send {
        std::future::ready(Ok(self.0.lock().unwrap().get(key.as_str()).cloned()))
    }
}

/// The `DuckLake` catalog of the test: its metadata file, its data and the directory of the
/// embedded extension the fixture loads.
struct Lake {
    metadata: PathBuf,
    data: PathBuf,
    extensions: PathBuf,
}

impl Lake {
    /// Commits `script` and returns the latest snapshot.
    fn commit(&self, script: &str) -> u64 {
        write_ducklake(&self.metadata, Some(&self.data), &self.extensions, script).unwrap()
    }

    fn location(&self) -> String {
        format!("ducklake:{}", self.metadata.to_string_lossy())
    }
}

/// The catalog state of the model with one version per relation, `snapshot`, named by its own
/// `document_id` snapshot `state-<snapshot>`.
fn catalog_state(model: &Path, snapshot: u64) -> Vec<u8> {
    let mut state: Value =
        serde_json::from_slice(&fs::read(model.join("catalog-state.json")).unwrap()).unwrap();
    state["document_id"]["snapshot"] = json!(format!("state-{snapshot}"));
    for relation in state["relations"].as_array_mut().unwrap() {
        let relation = relation.as_object_mut().unwrap();
        relation.remove("partitions");
        relation.insert(
            "version".to_owned(),
            json!({"origin": DATA_SOURCE, "snapshot": snapshot.to_string()}),
        );
    }
    serde_json::to_vec(&state).unwrap()
}

/// The manifest `id`, derived from the example `example`, over the two `DuckLake` tables of
/// `lake` at `snapshot`, whose `data_token` is `snapshot`.
fn manifest(example: &[u8], id: &str, lake: &Lake, snapshot: u64) -> Value {
    let mut manifest: Value = serde_json::from_slice(example).unwrap();
    let snapshot = snapshot.to_string();
    let location = lake.location();
    let table = |name: &str| {
        json!({
            "name": name, "physical": format!("shop.{name}"), "level": "A",
            "engine": "ducklake", "location": location, "encrypted": false,
            "data_version": snapshot, "data_token": snapshot, "live": false,
            "freshness": {}, "pin": {"kind": "ducklake_snapshot", "snapshot_id": snapshot},
            "quality": {"status": "passed", "passed": 0, "warned": 0, "failed": 0},
            "health": {"status": "healthy"}
        })
    };
    manifest["manifest_id"] = json!(id);
    manifest["state_document_id"]["snapshot"] = json!(format!("state-{snapshot}"));
    manifest["readable_until"] = json!("2999-12-31T00:00:00.000Z");
    manifest["catalogs"] =
        json!([{"engine": "ducklake", "location": location, "snapshot_id": snapshot}]);
    manifest["tables"] = json!([table("orders"), table("customers")]);
    manifest
}

/// Publishes, as Mergus would, the manifest `id` over `lake` at `snapshot`, with the catalog
/// documents it names.
fn publish(catalog: &MemoryCatalog, inputs: &Inputs, id: &str, lake: &Lake, snapshot: u64) {
    let manifest = manifest(&inputs.example, id, lake, snapshot);
    let schema = fs::read(inputs.model.join("catalog-schema.json")).unwrap();
    catalog.put("ducklake%3Aprod/schema/42.json", schema);
    catalog.put(
        &format!("ducklake%3Aprod/state/state-{snapshot}.json"),
        catalog_state(&inputs.model, snapshot),
    );
    catalog.put(
        &format!("manifests/{id}.json"),
        serde_json::to_vec(&manifest).unwrap(),
    );
}

/// The upstream inputs of the test.
struct Inputs {
    model: PathBuf,
    example: Vec<u8>,
}

/// The list of adoptions of the test, over its durable place and its catalog.
type Adoptions = AdoptionList<&'static Place, MemoryCatalog>;

/// The model registry of the test, over its durable place.
type Registry = DurableModelRegistry<&'static Place>;

/// Adopts the publication `id`, as an adoption would after its steps (SES-6.2, SES-6.6).
fn adopt(list: &Adoptions, publications: &Publications, catalog: &MemoryCatalog, id: &str) {
    let manifest = ManifestId::new(id).unwrap();
    let publication = block_on(read_manifest(catalog, &manifest)).unwrap();
    let at = SystemClock::new().now_utc();
    block_on(list.record(&publication, at)).unwrap();
    publications.adopt(publication, at);
}

/// The registry, with the conformance model registered and activated against the publication
/// offered (ADM-3.1, ADM-3.4).
fn registry(places: &'static Places, model: &Path, publications: &Publications) -> Arc<Registry> {
    let registry = DurableModelRegistry::new(
        places.durable(),
        Arc::new(SystemClock::new()),
        SecondApprover::NotRequired,
    );
    let administrator = Administrator::new(
        IssuerId::new("company".to_owned()).unwrap(),
        Subject::new("admin-1".to_owned()).unwrap(),
    );
    let state = publications.current();
    block_on(async {
        let content = fs::read(model.join("model.yaml")).unwrap();
        let registered = registry
            .register(content, None, &state, &administrator)
            .await
            .unwrap();
        let version = registered.entry().version.clone();
        registry
            .activate(&version, &state, &administrator)
            .await
            .unwrap();
    });
    Arc::new(registry)
}

/// The session component over the places, the adoptions and the registry (SES-2, SES-3).
fn sessions(
    places: &'static Places,
    publications: &Arc<Publications>,
    adoptions: Arc<Adoptions>,
    registry: &Arc<Registry>,
) -> Arc<SessionService<&'static Place, &'static WorkPlace>> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let settings = TicketSettings {
        resource: "https://a.test.example".to_owned(),
        environment: ENVIRONMENT.to_owned(),
        max_duration_seconds: 86_400,
        closed_sessions_poll: Duration::from_secs(5),
    };
    let tickets = block_on(SessionTickets::start(
        TicketKey::from_pkcs8(&TICKET_KEY).unwrap(),
        settings,
        places.durable(),
        places.work(),
        Arc::clone(&clock),
        Arc::new(SystemRandomness::new()),
    ))
    .unwrap();
    let services = SessionServices {
        publications: Arc::clone(publications),
        adoptions,
        models: Arc::clone(registry) as _,
        versions: Arc::clone(registry) as Arc<dyn ModelVersions>,
        compatibility: Arc::new(Compatible),
        time_zones: Arc::new(Zones),
        clock,
    };
    let settings = SessionSettings {
        default_duration_seconds: 28_800,
        max_duration_seconds: 86_400,
        allow_client_time_zone: false,
        expiry_margin_seconds: 3_600,
        business_time_zone: "UTC".to_owned(),
    };
    Arc::new(SessionService::new(Arc::new(tickets), services, settings))
}

/// The executor of one worker process, prepared at start for the locations of `lake`.
fn executor(program: PathBuf, root: &Path, lake: &Path) -> PoolExecutor {
    let declaration = PoolDeclaration {
        program,
        workers: NonZeroUsize::MIN,
        resources: LaneResources::new(256 << 20, NonZeroU32::MIN, 64 << 20),
        temporary_root: root.join("temporary"),
        source_locations: vec![lake.to_string_lossy().into_owned()],
        recycling: Recycling::new(NonZeroU64::MAX, Duration::from_secs(3600)),
        cancel_grace: Duration::from_secs(5),
    };
    let pool = WorkerPool::start(declaration, &Directories, Arc::new(SystemClock::new())).unwrap();
    let data_sources = BTreeSet::from([DATA_SOURCE.to_owned()]);
    PoolExecutor::new(Arc::new(pool), data_sources, Arc::new(NoKeys))
}

/// Opens a session now on `path` and returns its ticket (SES-3).
fn open_session(path: &QueryPath) -> SessionTicket {
    let received = path.received_session(
        path.receive(Door::Api, Purpose::Query).unwrap().request_id,
        Door::Api,
        "openSession",
    );
    let operation = SessionOperation::Open(OpenSessionBody::default());
    let reply = block_on(path.session(&received, &analyst(), &operation, None)).unwrap();
    let SessionReply::Session(session) = reply else {
        panic!("opening answers a session");
    };
    session.ticket.unwrap()
}

/// The total and the payload of the receipt of the question asked on `path`, with `ticket`; the
/// receipt is kept, as the door keeps the receipt of an `arrow` result (API-4.2).
fn ask(path: &QueryPath, ticket: Option<&SessionTicket>) -> (i128, Value) {
    let session = ticket.map_or_else(String::new, |ticket| {
        format!(r#", "session": "{}""#, ticket.as_str())
    });
    let body = QUESTION.replace("SESSION", &session);
    let request = check_request(body.as_bytes(), RequestSizeLimit::DEFAULT).unwrap();
    let received = path.receive(Door::Api, Purpose::Query).unwrap();
    let items = block_on(async {
        let mut stream = path.query(&received, &analyst(), &request).await.unwrap();
        let mut items = Vec::new();
        while let Some(item) = stream.next().await {
            items.push(item);
        }
        items
    });
    let Some(ResultItem::Receipt(receipt)) = items.last() else {
        panic!("the result ends with its receipt: {items:?}");
    };
    block_on(path.keep_receipt(received.request_id, &analyst(), receipt)).unwrap();
    (total(&items), summary::decoded(receipt.as_str()).1)
}

/// The `request_id` of the question asked on `path` with `ticket`, whose receipt is kept as the
/// door keeps it (API-4.2, RCP-5.1).
fn ask_and_keep(path: &QueryPath, ticket: &SessionTicket) -> String {
    let body = QUESTION.replace("SESSION", &format!(r#", "session": "{}""#, ticket.as_str()));
    let request = check_request(body.as_bytes(), RequestSizeLimit::DEFAULT).unwrap();
    let received = path.receive(Door::Api, Purpose::Query).unwrap();
    block_on(async {
        let mut stream = path.query(&received, &analyst(), &request).await.unwrap();
        while let Some(item) = stream.next().await {
            if let ResultItem::Receipt(receipt) = item {
                let id = received.request_id;
                path.keep_receipt(id, &analyst(), &receipt).await.unwrap();
            }
        }
    });
    received.request_id.to_string()
}

/// The request path of one replica over the real components and the session component.
fn query_path(
    places: &'static Places,
    publications: &Arc<Publications>,
    registry: Arc<Registry>,
    sessions: Arc<dyn accipiter_core::interfaces::Sessions>,
    executor: PoolExecutor,
    adoptions: Arc<Adoptions>,
) -> QueryPath {
    let audit = AuditLog::new(
        places.durable(),
        SystemClock::new(),
        Sealing::new(
            MasterKey::new([0x5a; 32]),
            Arc::new(SystemRandomness::new()),
        ),
    )
    .unwrap();
    block_on(audit.start()).unwrap();
    let key = ReceiptKey::from_pkcs8(&RECEIPT_KEY).unwrap();
    let signer = ReceiptSigner::new(key, places.durable(), SystemClock::new());
    let identity_stage = RequestPath::new(Components {
        clock: Arc::new(SystemClock::new()),
        randomness: Arc::new(SystemRandomness::new()),
        validator: Arc::new(NoTokens),
        events: Arc::new(Ignored),
        development: None,
    });
    let owner = OwnerDigestKey::new(&[0x4f; 32]);
    let (compiler, discover) =
        unwatched_support::over_models(Arc::clone(&registry) as _, DiscoverSettings::default());
    QueryPath::new(
        Arc::new(identity_stage),
        DataComponents {
            clock: Arc::new(SystemClock::new()),
            limits: Arc::new(limits((60, 2))),
            models: Arc::clone(&registry) as _,
            regeneration: regeneration(places, Arc::clone(&registry) as _, adoptions),
            registry,
            publication: Arc::clone(publications) as Arc<dyn CurrentPublication>,
            compiler,
            discover,
            executors: vec![Arc::new(executor)],
            receipts: Arc::new(ReceiptComponent::new(signer)),
            audit: Arc::new(audit),
            audit_reader: session_pin_support::audit_reader(places),
            kept_receipts: Arc::new(DurableReceipts::new(places.durable(), owner.clone())),
            statuses: Arc::new(DurableRequestStatuses::new(places.durable(), owner)),
            sessions,
            business_time_zone: "UTC".to_owned(),
            audit_retention_days: NonZeroU32::new(1825).unwrap(),
            readiness: Vec::new(),
            usage: Arc::new(session_pin_support::NoUsage),
        },
    )
}

/// The replica of the test, over its lake, its catalog and its list of adoptions.
struct Replica {
    root: PathBuf,
    inputs: Inputs,
    lake: Lake,
    catalog: MemoryCatalog,
    adoptions: Arc<Adoptions>,
    publications: Arc<Publications>,
    path: QueryPath,
}

impl Replica {
    /// The replica under `root`, whose lake holds the data of the model at its first snapshot,
    /// published as [`FIRST`] and adopted; and that snapshot.
    fn start(root: PathBuf, inputs: Inputs, program: PathBuf) -> (Self, u64) {
        let places = places(&root);
        let lake_directory = new_directory(&root, "lake");
        let lake = Lake {
            metadata: lake_directory.join("conformance.ducklake"),
            data: lake_directory.join("files"),
            extensions: new_directory(&root, "fixture-extensions"),
        };
        let data = fs::read_to_string(inputs.model.join("data.sql")).unwrap();
        let first = lake.commit(&format!("USE lake;\n{data}\nUSE memory;"));
        let catalog = MemoryCatalog::default();
        let environment = MergusEnvironment::new(ENVIRONMENT).unwrap();
        let adoptions = Arc::new(AdoptionList::new(
            places.durable(),
            catalog.clone(),
            environment,
        ));
        let publications = Arc::new(Publications::new());
        publish(&catalog, &inputs, FIRST, &lake, first);
        adopt(&adoptions, &publications, &catalog, FIRST);
        let registry = registry(places, &inputs.model, &publications);
        let sessions = sessions(places, &publications, Arc::clone(&adoptions), &registry);
        let executor = executor(program, &root, &lake_directory);
        let adopted = Arc::clone(&adoptions);
        let path = query_path(places, &publications, registry, sessions, executor, adopted);
        let replica = Self {
            root,
            inputs,
            lake,
            catalog,
            adoptions,
            publications,
            path,
        };
        (replica, first)
    }

    /// Commits `script` to the lake, publishes its snapshot as `id` and adopts it.
    fn publish_later(&self, script: &str, id: &str) -> u64 {
        let snapshot = self.lake.commit(script);
        publish(&self.catalog, &self.inputs, id, &self.lake, snapshot);
        adopt(&self.adoptions, &self.publications, &self.catalog, id);
        snapshot
    }
}

#[test]
fn rec_5_1_ses_1_3_a_ticket_keeps_reading_its_ducklake_publication_after_a_later_one() {
    let (Some((model, example)), Some(program)) = (upstream(), worker_program()) else {
        return;
    };
    let inputs = Inputs {
        example: fs::read(&example).unwrap(),
        model,
    };
    let root = std::env::temp_dir().join(format!("accipiter-session-pin-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (replica, first) = Replica::start(root, inputs, program);
    let path = &replica.path;

    let ticket = open_session(path);
    let insert = "INSERT INTO lake.shop.orders VALUES (4, DATE '2026-10-01', 'OPEN', 100);";
    assert!(replica.publish_later(insert, LATER) > first);

    let (pinned, receipt_of_ticket) = ask(path, Some(&ticket));
    assert_eq!(pinned, 22, "the ticket reads the snapshot it pinned");
    assert_eq!(receipt_of_ticket["manifest_id"], FIRST);
    assert!(receipt_of_ticket["session_id"].is_string());
    assert_eq!(receipt_of_ticket["confidence"], "verifiable");
    assert_eq!(receipt_of_ticket["notices"], json!([]));
    assert!(receipt_of_ticket["repeatable_until"].is_string());

    let (current, receipt) = ask(path, None);
    assert_eq!(
        current, 122,
        "a request without a ticket reads the publication offered"
    );
    assert_eq!(receipt["manifest_id"], LATER);
    assert_eq!(receipt["session_id"], Value::Null);

    let (again, repeated) = ask(path, Some(&ticket));
    assert_eq!(
        again, 22,
        "the same figures for the whole session (SES-1.3)"
    );
    summary::tst_2_9_the_repeat_and_the_summary_of_the_session(
        path,
        &ticket,
        FIRST,
        &receipt_of_ticket,
        &repeated,
    );
    let _ = fs::remove_dir_all(&replica.root);
}

#[test]
fn rcp_5_2_test_case_20_a_pinned_request_is_regenerated_with_its_publication_of_then() {
    let (Some((model, example)), Some(program)) = (upstream(), worker_program()) else {
        return;
    };
    let inputs = Inputs {
        example: fs::read(&example).unwrap(),
        model,
    };
    let root = std::env::temp_dir().join(format!("accipiter-regeneration-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (replica, _) = Replica::start(root, inputs, program);
    let path = &replica.path;
    let ticket = open_session(path);
    replica.publish_later(
        "INSERT INTO lake.shop.orders VALUES (5, DATE '2026-10-02', 'OPEN', 1);",
        LATER,
    );
    let request_id = ask_and_keep(path, &ticket);
    let auditor = accipiter_core::Identity {
        subject: Subject::new("auditor-1".to_owned()).unwrap(),
        scopes: BTreeSet::from([accipiter_core::Scope::Audit, accipiter_core::Scope::Operate]),
        ..analyst()
    };
    let caller = AuditCaller {
        request_id: path.receive(Door::Api, Purpose::Query).unwrap().request_id,
        door: Door::Api,
        identity: &auditor,
    };
    let full = block_on(path.full_receipt(caller, &request_id)).unwrap();
    assert_eq!(full["regeneration_notice"], Value::Null, "same plan_hash");
    assert_eq!(full["receipt"]["manifest_id"], FIRST);
    assert_ne!(full["tables"], json!([]));
    assert_ne!(full["lineage"], json!([]));
    let technical = block_on(path.technical_receipt(caller, &request_id)).unwrap();
    assert_eq!(technical["outcome"]["status"], "ok");
    let _ = fs::remove_dir_all(&replica.root);
}
