//! One replica of the request path over the real components and a Menura conformance model, wired
//! by hand, and what its places hold after a request.

#![allow(dead_code, reason = "each test uses only part of the helpers")]

#[path = "../patient_audit/mod.rs"]
pub mod patient_audit;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use accipiter_core::{
    AccessToken, Components, DataComponents, EventSink, IdentityRecord, ProofContext, QueryPath,
    RequestPath, ResultItem, TokenValidator, ValidatedIdentity,
};
use accipiter_executor_duckdb::fixtures::create_database;
use accipiter_executor_duckdb::{
    DirectoryNotPrivate, LaneResources, PoolDeclaration, PoolExecutor, PrivateDirectoryCheck,
    Recycling, SecretText, SourceKeys, WorkerPool,
};
use accipiter_limits::{
    CircuitSettings, LaneLimits, LaneSettings, Limits, LimitsSettings, declared_memory,
};
use accipiter_ports::{
    Administrator, AdoptedPublication, ByteSize, CatalogDocuments, CircuitChange, Clock,
    DiscoverSettings, Identity, IdentityRejection, IssuerId, Lane, LimitsMonitor, ManifestId,
    ModelRegistry, PersonalColumns, PublicationManifest, PublicationState, PublishedTable, Scope,
    Subject, SystemClock, SystemRandomness, UserType, UtcTimestamp,
};
use accipiter_receipt::{ReceiptComponent, ReceiptKey, ReceiptSigner};
use accipiter_semantic::{DurableModelRegistry, SecondApprover};
use accipiter_storage::places::{
    LocalDeclaration, MaxBytes, PlaceDeclaration, PlaceLocation, Places, StorageDeclaration,
};
use accipiter_storage::secrets::SecretReader;
use arrow::array::{Array, Int64Array};
use arrow::compute::cast;
use arrow::datatypes::DataType;

use self::patient_audit::patient_audit;

pub use crate::common::stored_files;

/// The Menura commit of TEC-3.
pub const MENURA_COMMIT: &str = "1f5b3a1a2206236c17aa5cbde71cf989d674043c";
/// The conformance model of the test.
pub const MODEL: &str = "cat-state-valid-001";
/// The session settings under which Menura fills the data of a case (Menura CS-4.2).
pub const MENURA_SESSION: &str =
    "LOAD icu; SET TimeZone = 'America/La_Paz'; SET integer_division = true;";
pub const MANIFEST: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
/// The Ed25519 private key of RFC 8410, section 10.3, in PKCS#8 DER.
pub const SIGNING_KEY: [u8; 48] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
    0xd4, 0xee, 0x72, 0xdb, 0xf9, 0x13, 0x58, 0x4a, 0xd5, 0xb6, 0xd8, 0xf1, 0xf7, 0x69, 0xf8, 0xad,
    0x3a, 0xfe, 0x7c, 0x28, 0xcb, 0xf1, 0xd4, 0xfb, 0xe0, 0x97, 0xa8, 0x8f, 0x44, 0x75, 0x58, 0x42,
];

/// Present only outside CI; in CI a missing input fails.
pub fn present(path: PathBuf, what: &str) -> Option<PathBuf> {
    if path.exists() {
        return Some(path);
    }
    assert!(std::env::var_os("CI").is_none(), "{what} is absent");
    println!("skip: {what} is absent");
    None
}

pub fn conformance_model() -> Option<PathBuf> {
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
pub fn worker_program() -> Option<PathBuf> {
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
pub struct Directories;

impl PrivateDirectoryCheck for Directories {
    fn create(&self, path: &Path) -> Result<(), DirectoryNotPrivate> {
        fs::create_dir_all(path).map_err(|_| DirectoryNotPrivate)
    }

    fn check(&self, _path: &Path) -> Result<(), DirectoryNotPrivate> {
        Ok(())
    }
}

#[derive(Debug)]
pub struct NoKeys;

impl SourceKeys for NoKeys {
    fn encryption_key(&self, _physical: &str) -> Option<SecretText> {
        None
    }
}

/// Validates no token: this test hands the identity to the core directly.
pub struct NoTokens;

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

pub struct Ignored;

impl EventSink for Ignored {
    fn record(&self, _record: &IdentityRecord) {}
}

pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

pub fn new_directory(root: &Path, name: &str) -> PathBuf {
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
pub fn places(root: &Path) -> &'static Places {
    let local = |name: &str| PlaceDeclaration {
        location: PlaceLocation::Local {
            path: new_directory(root, name),
        },
        max_bytes: MaxBytes::new(1 << 24).unwrap(),
    };
    let declaration = StorageDeclaration {
        s3: None,
        durable: local("durable"),
        durable_expiry: None,
        seals: local("seals"),
        work: local("work"),
        local_temporary: LocalDeclaration {
            path: new_directory(root, "local_temp"),
            max_bytes: MaxBytes::new(1 << 24).unwrap(),
        },
        seals_copy: None,
    };
    let secrets = SecretReader::open(new_directory(root, "secrets")).unwrap();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    Box::leak(Box::new(
        block_on(Places::open(&declaration, &secrets, clock)).unwrap(),
    ))
}

/// The data of the model in a `DuckDB` file, read as `live` tables, as the manifest states them.
pub fn tables(model: &Path, data: &Path) -> Vec<PublishedTable> {
    let file = data.join(format!("{MODEL}.duckdb"));
    let script = format!(
        "{MENURA_SESSION}\n{}",
        fs::read_to_string(model.join("data.sql")).unwrap()
    );
    create_database(&file, &[], &script).unwrap();
    ["orders", "customers"]
        .iter()
        .map(|name| crate::common::live_table(name, &file))
        .collect()
}

pub fn executor(program: PathBuf, root: &Path) -> PoolExecutor {
    let pool = worker_pool(program, root);
    let data_sources = BTreeSet::from(["conformance:catalog".to_owned()]);
    PoolExecutor::new(pool, data_sources, Arc::new(NoKeys))
}

pub fn worker_pool(program: PathBuf, root: &Path) -> Arc<WorkerPool> {
    let declaration = PoolDeclaration {
        program,
        workers: NonZeroUsize::MIN,
        resources: LaneResources::new(256 << 20, NonZeroU32::MIN, 64 << 20),
        temporary_root: root.join("temporary"),
        source_locations: vec![root.join("data").to_string_lossy().into_owned()],
        recycling: Recycling::new(NonZeroU64::MAX, Duration::from_secs(3600)),
        cancel_grace: Duration::from_secs(5),
    };
    Arc::new(WorkerPool::start(declaration, &Directories, Arc::new(SystemClock::new())).unwrap())
}

pub fn analyst() -> Identity {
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

pub fn limits() -> Limits {
    let lane = LaneLimits {
        timeout: Duration::from_secs(30),
        max_rows: 1_000,
        max_result_bytes: ByteSize::new(1 << 20),
        requests_per_minute: NonZeroU64::new(60).unwrap(),
        concurrent_requests: NonZeroU64::new(2).unwrap(),
        worker_memory: ByteSize::new(256 << 20),
        worker_temp: ByteSize::new(64 << 20),
    };
    one_lane(lane)
}

/// Nobody is told what happens in the lanes.
struct Unwatched;

impl LimitsMonitor for Unwatched {
    fn occupancy(&self, _lane: &Lane, _busy: u64, _queued: u64) {}
    fn waited(&self, _lane: &Lane, _wait: Duration) {}
    fn circuit(&self, _change: &CircuitChange) {}
    fn declared(&self, _source: &str) {}
}

/// The limits component of the one lane `screen`, with one worker process and the limits
/// `general`.
fn one_lane(general: LaneLimits) -> Limits {
    let screen = LaneSettings {
        limits: general,
        workers: NonZeroU64::MIN,
        worker_threads: NonZeroU32::MIN,
        queue_length: NonZeroU64::new(60).unwrap(),
        queue_wait: Duration::from_secs(10),
        daily_quota_seconds: None,
    };
    let lanes = vec![(Lane::new("screen".to_owned()), screen)];
    let settings = LimitsSettings {
        defaults: general,
        memory: declared_memory(&lanes, 0, 0, None),
        lanes,
        overrides: Vec::new(),
        sources: BTreeMap::new(),
        circuit: CircuitSettings {
            failures_to_open: NonZeroU64::new(5).unwrap(),
            probe_interval: Duration::from_secs(10),
        },
    };
    Limits::new(&settings, Arc::new(SystemClock::new()), Arc::new(Unwatched))
}

/// The sum of the one column of the result, whatever integer width the engine gives it.
pub fn total(items: &[ResultItem]) -> i128 {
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

/// The publication of `tables`, none of whose columns is personal.
pub fn adopted_publication(model: &Path, tables: Vec<PublishedTable>) -> PublicationState {
    let catalog = CatalogDocuments::new(
        fs::read(model.join("catalog-schema.json")).unwrap(),
        fs::read(model.join("catalog-state.json")).unwrap(),
    );
    let mut personal = PersonalColumns::new();
    for table in &tables {
        personal.add_table(&table.physical, []);
    }
    let manifest = PublicationManifest {
        published_at: "2026-11-28T06:00:00Z".to_owned().try_into().unwrap(),
        readable_until: UtcTimestamp::from_unix_nanoseconds(i128::from(i64::MAX)),
        tables,
    };
    PublicationState::Adopted(
        AdoptedPublication::new(
            ManifestId::new(MANIFEST).unwrap(),
            UtcTimestamp::from_unix_nanoseconds(0),
            catalog,
        )
        .with_manifest(manifest)
        .with_personal_columns(personal),
    )
}

/// The registry, with the conformance model registered and activated (ADM-3.1, ADM-3.4).
pub fn registry(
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

pub fn receipts(
    places: &'static Places,
) -> ReceiptComponent<&'static accipiter_storage::places::Place, SystemClock> {
    let signer = ReceiptSigner::new(
        ReceiptKey::from_pkcs8(&SIGNING_KEY).unwrap(),
        places.durable(),
        SystemClock::new(),
    );
    ReceiptComponent::new(signer)
}

/// The request path of one replica over the real components.
pub fn query_path(model: &Path, program: PathBuf, root: &Path) -> QueryPath {
    query_path_with(model, program, root, DiscoverSettings::default())
}

/// The same, whose discover functions have the settings `settings`.
pub fn query_path_with(
    model: &Path,
    program: PathBuf,
    root: &Path,
    settings: DiscoverSettings,
) -> QueryPath {
    let places = places(root);
    let publication = adopted_publication(model, tables(model, &new_directory(root, "data")));
    let registry = Arc::new(registry(places, model, &publication));
    let audit = patient_audit(
        places.durable(),
        SystemClock::new(),
        crate::common::sealing(),
    );
    block_on(audit.start()).unwrap();
    let identity_stage = RequestPath::new(Components {
        clock: Arc::new(SystemClock::new()),
        randomness: Arc::new(SystemRandomness::new()),
        validator: Arc::new(NoTokens),
        events: Arc::new(Ignored),
        development: None,
    });
    let (compiler, discover) =
        crate::unwatched_support::over_models(Arc::clone(&registry) as _, settings);
    QueryPath::new(
        Arc::new(identity_stage),
        DataComponents {
            clock: Arc::new(SystemClock::new()),
            limits: Arc::new(limits()),
            models: Arc::clone(&registry) as Arc<dyn accipiter_core::interfaces::ActiveModels>,
            regeneration: crate::common::regeneration(places, Arc::clone(&registry) as _),
            registry,
            publication: Arc::new(publication),
            compiler,
            discover,
            executors: vec![Arc::new(executor(program, root))],
            receipts: Arc::new(receipts(places)),
            audit: Arc::new(audit),
            audit_reader: crate::common::audit_reader(places),
            kept_receipts: crate::common::kept_receipts(places.durable()),
            statuses: crate::common::statuses(places.durable()),
            sessions: Arc::new(crate::common::NoSessions),
            business_time_zone: "UTC".to_owned(),
            audit_retention_days: NonZeroU32::new(1825).unwrap(),
            readiness: Vec::new(),
            usage: Arc::new(crate::common::NoUsage),
        },
    )
}

/// The `request` end records of the audit log of the replica under `root`. Each object is a
/// group, the array of its records (AUD-6.5).
pub fn end_records(root: &Path) -> Vec<serde_json::Value> {
    stored_files(&root.join("durable/audit"))
        .into_iter()
        .flat_map(|(_, content)| {
            match serde_json::from_slice::<serde_json::Value>(&content).unwrap() {
                serde_json::Value::Array(group) => group,
                other => panic!("an audit object is a group: {other}"),
            }
        })
        .filter(|record| record["kind"] == "request" && record["phase"] == "end")
        .collect()
}

pub fn fresh_root(test: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("accipiter-{test}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    root
}
