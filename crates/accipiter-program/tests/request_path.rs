//! The real chain of the request path, wired by hand: the core with `accipiter-limits`, the
//! model registry and the compiler of `accipiter-semantic`, the `DuckDB` worker processes,
//! `accipiter-audit` and `accipiter-receipt` over a local durable place, from the request to the
//! signed receipt and its status (REC-1.1, REC-11, RCP-1.1, API-6.1).
//!
//! The model, its catalog documents and its data are the Menura conformance model
//! `cat-state-valid-001` at the commit of TEC-3 (TST-3.5); nothing of them is copied here.
//! Without them, or without the worker binary, the test prints one skip line, or fails when `CI`
//! is set.

#![cfg(test)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use accipiter_audit::AuditLog;
use accipiter_contracts::common::Door;
use accipiter_contracts::documents::audit_record::Purpose;
use accipiter_contracts::stage_one::{RequestSizeLimit, check_request};
use accipiter_core::{
    AccessToken, Components, DataComponents, EventSink, IdentityRecord, ProofContext, QueryPath,
    RequestPath, ResultItem, TokenValidator, ValidatedIdentity,
};
use accipiter_executor_duckdb::fixtures::create_database;
use accipiter_executor_duckdb::{
    DirectoryNotPrivate, LaneResources, PinKind, PoolDeclaration, PoolExecutor,
    PrivateDirectoryCheck, Publication, PublishedTable, Recycling, SecretText, SourceKeys,
    WorkerPool,
};
use accipiter_limits::{LaneLimits, Limits};
use accipiter_ports::{
    Administrator, AdoptedPublication, ByteSize, CatalogDocuments, Clock, Identity,
    IdentityRejection, IssuerId, Lane, ManifestId, ModelRegistry, PublicationState, Scope, Subject,
    SystemClock, SystemRandomness, UserType, UtcTimestamp,
};
use accipiter_receipt::{ReceiptComponent, ReceiptKey, ReceiptSigner};
use accipiter_semantic::{DurableModelRegistry, SecondApprover, SemanticCompiler};
use accipiter_storage::places::{
    LocalDeclaration, MaxBytes, PlaceDeclaration, PlaceLocation, Places, StorageDeclaration,
};
use accipiter_storage::receipts::DurableReceipts;
use accipiter_storage::requests::DurableRequestStatuses;
use accipiter_storage::secrets::SecretsDirectory;
use arrow::array::{Array, Int64Array};
use arrow::compute::cast;
use arrow::datatypes::DataType;

/// The Menura commit of TEC-3.
const MENURA_COMMIT: &str = "eee4a1b059b37b569ba2580816ba82cced80f5be";
/// The conformance model of the test.
const MODEL: &str = "cat-state-valid-001";
/// The session settings under which Menura fills the data of a case (Menura CS-4.2).
const MENURA_SESSION: &str =
    "LOAD icu; SET TimeZone = 'America/La_Paz'; SET integer_division = true;";
const MANIFEST: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
/// The Ed25519 private key of RFC 8410, section 10.3, in PKCS#8 DER.
const SIGNING_KEY: [u8; 48] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
    0xd4, 0xee, 0x72, 0xdb, 0xf9, 0x13, 0x58, 0x4a, 0xd5, 0xb6, 0xd8, 0xf1, 0xf7, 0x69, 0xf8, 0xad,
    0x3a, 0xfe, 0x7c, 0x28, 0xcb, 0xf1, 0xd4, 0xfb, 0xe0, 0x97, 0xa8, 0x8f, 0x44, 0x75, 0x58, 0x42,
];

/// Present only outside CI; in CI a missing input fails.
fn present(path: PathBuf, what: &str) -> Option<PathBuf> {
    if path.exists() {
        return Some(path);
    }
    assert!(std::env::var_os("CI").is_none(), "{what} is absent");
    println!("skip: {what} is absent");
    None
}

fn conformance_model() -> Option<PathBuf> {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/upstream/menura")
        .join(MENURA_COMMIT)
        .join("conformance/models")
        .join(MODEL);
    present(
        directory,
        "the Menura conformance model (run `just upstream`)",
    )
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

#[derive(Debug)]
struct Directories;

impl PrivateDirectoryCheck for Directories {
    fn create(&self, path: &Path) -> Result<(), DirectoryNotPrivate> {
        fs::create_dir_all(path).map_err(|_| DirectoryNotPrivate)
    }

    fn check(&self, _path: &Path) -> Result<(), DirectoryNotPrivate> {
        Ok(())
    }
}

#[derive(Debug)]
struct NoKeys;

impl SourceKeys for NoKeys {
    fn encryption_key(&self, _physical: &str) -> Option<SecretText> {
        None
    }
}

/// Validates no token: this test hands the identity to the core directly.
struct NoTokens;

impl TokenValidator for NoTokens {
    fn validate(
        &self,
        _token: &AccessToken,
        _proof: Option<&ProofContext>,
        _now: UtcTimestamp,
    ) -> Result<ValidatedIdentity, IdentityRejection> {
        Err(IdentityRejection::SignatureInvalid)
    }
}

struct Ignored;

impl EventSink for Ignored {
    fn record(&self, _record: &IdentityRecord) {}
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

fn new_directory(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(&path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    path
}

/// The places of the replica, all local, for the whole test.
fn places(root: &Path) -> &'static Places {
    let local = |name: &str| PlaceDeclaration {
        location: PlaceLocation::Local {
            path: new_directory(root, name),
        },
        max_bytes: MaxBytes::new(1 << 24).unwrap(),
    };
    let declaration = StorageDeclaration {
        s3: None,
        durable: local("durable"),
        seals: local("seals"),
        work: local("work"),
        local_temporary: LocalDeclaration {
            path: new_directory(root, "local_temp"),
            max_bytes: MaxBytes::new(1 << 24).unwrap(),
        },
    };
    let secrets = SecretsDirectory::open(new_directory(root, "secrets")).unwrap();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    Box::leak(Box::new(
        block_on(Places::open(&declaration, &secrets, clock)).unwrap(),
    ))
}

/// The data of the model in a `DuckDB` file, read as `live` tables.
fn tables(model: &Path, data: &Path) -> Vec<PublishedTable> {
    let file = data.join(format!("{MODEL}.duckdb"));
    let script = format!(
        "{MENURA_SESSION}\n{}",
        fs::read_to_string(model.join("data.sql")).unwrap()
    );
    create_database(&file, &[], &script).unwrap();
    ["shop.orders", "shop.customers"]
        .iter()
        .map(|source| PublishedTable {
            physical: (*source).to_owned(),
            engine: "duckdb".to_owned(),
            location: file.to_string_lossy().into_owned(),
            encrypted: false,
            pin: PinKind::Live,
        })
        .collect()
}

fn executor(program: PathBuf, root: &Path, tables: Vec<PublishedTable>) -> PoolExecutor {
    let declaration = PoolDeclaration {
        program,
        workers: NonZeroUsize::MIN,
        resources: LaneResources::new(256 << 20, NonZeroU32::MIN, 64 << 20),
        temporary_root: root.join("temporary"),
        source_locations: vec![root.join("data").to_string_lossy().into_owned()],
        recycling: Recycling::new(NonZeroU64::MAX, Duration::from_secs(3600)),
        cancel_grace: Duration::from_secs(5),
    };
    let pool = WorkerPool::start(declaration, &Directories, Arc::new(SystemClock::new())).unwrap();
    let publication = Publication {
        id: MANIFEST.to_owned(),
        readable_until: UtcTimestamp::from_unix_nanoseconds(i128::from(i64::MAX)),
        tables,
    };
    let data_sources = BTreeSet::from(["conformance:catalog".to_owned()]);
    PoolExecutor::new(Arc::new(pool), publication, data_sources, Arc::new(NoKeys))
}

fn analyst() -> Identity {
    Identity {
        issuer_id: IssuerId::new("company".to_owned()).unwrap(),
        subject: Subject::new("analyst-1".to_owned()).unwrap(),
        user_type: UserType::Internal,
        lane: Lane::new("screen".to_owned()),
        scopes: BTreeSet::from([Scope::Query]),
        roles: BTreeSet::from(["analyst".to_owned()]),
        attributes: BTreeMap::new(),
        actor: None,
        token_id: None,
        expires_at: UtcTimestamp::from_unix_nanoseconds(i128::from(i64::MAX)),
    }
}

fn limits() -> Limits {
    let lane = LaneLimits {
        timeout: Duration::from_secs(30),
        max_rows: 1_000,
        max_result_bytes: ByteSize::new(1 << 20),
        requests_per_minute: NonZeroU64::new(60).unwrap(),
        concurrent_requests: NonZeroU64::new(2).unwrap(),
        worker_memory: ByteSize::new(256 << 20),
        worker_temp: ByteSize::new(64 << 20),
    };
    Limits::new(lane, Arc::new(SystemClock::new()))
}

/// The sum of the one column of the result, whatever integer width the engine gives it.
fn total(items: &[ResultItem]) -> i128 {
    items
        .iter()
        .filter_map(|item| match item {
            ResultItem::Batch(batch) => Some(batch.column(0).clone()),
            _ => None,
        })
        .map(|column| {
            let column = cast(&column, &DataType::Int64).unwrap();
            let values = column.as_any().downcast_ref::<Int64Array>().unwrap();
            values.iter().flatten().map(i128::from).sum::<i128>()
        })
        .sum()
}

fn adopted_publication(model: &Path) -> PublicationState {
    let catalog = CatalogDocuments::new(
        fs::read(model.join("catalog-schema.json")).unwrap(),
        fs::read(model.join("catalog-state.json")).unwrap(),
    );
    PublicationState::Adopted(AdoptedPublication::new(
        ManifestId::new(MANIFEST).unwrap(),
        UtcTimestamp::from_unix_nanoseconds(0),
        catalog,
    ))
}

/// The registry, with the conformance model registered and activated (ADM-3.1, ADM-3.4).
fn registry(
    places: &'static Places,
    model: &Path,
    publication: &PublicationState,
) -> DurableModelRegistry<&'static accipiter_storage::places::Place> {
    let registry = DurableModelRegistry::new(
        places.durable(),
        Arc::new(SystemClock::new()),
        SecondApprover::NotRequired,
    );
    let administrator = Administrator::new(
        IssuerId::new("company".to_owned()).unwrap(),
        Subject::new("admin-1".to_owned()).unwrap(),
    );
    block_on(async {
        let content = fs::read(model.join("model.yaml")).unwrap();
        let registered = registry
            .register(content, None, publication, &administrator)
            .await
            .unwrap();
        let version = registered.entry().version.clone();
        registry
            .activate(&version, publication, &administrator)
            .await
            .unwrap();
    });
    registry
}

fn receipts(
    places: &'static Places,
) -> ReceiptComponent<&'static accipiter_storage::places::Place, SystemClock> {
    let signer = ReceiptSigner::new(
        ReceiptKey::from_pkcs8(&SIGNING_KEY).unwrap(),
        places.durable(),
        SystemClock::new(),
    );
    ReceiptComponent::new(
        signer,
        accipiter_receipt::Publication {
            manifest_id: MANIFEST.to_owned().try_into().unwrap(),
            published_at: "2026-11-28T06:00:00Z".to_owned().try_into().unwrap(),
        },
    )
}

/// The request path of one replica over the real components.
fn query_path(model: &Path, program: PathBuf, root: &Path) -> QueryPath {
    let places = places(root);
    let data = new_directory(root, "data");
    let publication = adopted_publication(model);
    let registry = Arc::new(registry(places, model, &publication));
    let audit = AuditLog::new(
        places.durable(),
        SystemClock::new(),
        &SystemRandomness::new(),
    )
    .unwrap();
    block_on(audit.start()).unwrap();
    let identity_stage = RequestPath::new(Components {
        clock: Arc::new(SystemClock::new()),
        randomness: Arc::new(SystemRandomness::new()),
        validator: Arc::new(NoTokens),
        events: Arc::new(Ignored),
        development: None,
    });
    QueryPath::new(
        Arc::new(identity_stage),
        DataComponents {
            clock: Arc::new(SystemClock::new()),
            limits: Arc::new(limits()),
            models: Arc::clone(&registry) as Arc<dyn accipiter_core::interfaces::ActiveModels>,
            registry,
            publication: Arc::new(publication),
            compiler: Arc::new(SemanticCompiler),
            executors: vec![Arc::new(executor(program, root, tables(model, &data)))],
            receipts: Arc::new(receipts(places)),
            audit: Arc::new(audit),
            kept_receipts: Arc::new(DurableReceipts::new(places.durable())),
            statuses: Arc::new(DurableRequestStatuses::new(places.durable())),
            business_time_zone: "UTC".to_owned(),
        },
    )
}

#[test]
fn rec_1_1_a_request_runs_the_real_chain_to_a_signed_receipt() {
    let (Some(model), Some(program)) = (conformance_model(), worker_program()) else {
        return;
    };
    let root = std::env::temp_dir().join(format!("accipiter-request-path-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let path = query_path(&model, program, &root);
    let body = br#"{"contract": "accipiter.request", "contract_version": "1.0.0",
        "query": {"metrics": [{"metric": "total_amount", "alias": "total_amount"}]},
        "reference_time": "2026-11-15T12:00:00-04:00"}"#;
    let request = check_request(body, RequestSizeLimit::DEFAULT).unwrap();
    let received = path.receive(Door::Api, Purpose::Query).unwrap();
    let items = block_on(async {
        let mut stream = path.query(&received, &analyst(), &request).await.unwrap();
        let mut items = Vec::new();
        while let Some(item) = stream.next().await {
            items.push(item);
        }
        items
    });
    assert_eq!(total(&items), 22, "{items:?}");
    let Some(ResultItem::Receipt(receipt)) = items.last() else {
        panic!("the result ends with its receipt: {items:?}");
    };
    assert_eq!(receipt.as_str().split('.').count(), 3, "a compact JWS");
    let chains = fs::read_dir(root.join("durable/audit")).unwrap().count();
    assert_eq!(chains, 1, "one chain");
    let reading = path.receive(Door::Api, Purpose::Query).unwrap().request_id;
    let requested = received.request_id.to_string();
    let status = block_on(path.request_status(reading, &analyst(), &requested)).unwrap();
    assert_eq!(
        status.state.name(),
        "succeeded",
        "API-6.1 over the durable place"
    );
}
