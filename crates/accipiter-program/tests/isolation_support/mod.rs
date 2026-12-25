//! The replica of the isolation and silence tests (TST-2.4, TST-2.4a, TST-2.5): the real
//! components wired by hand behind the real API door, over the conformance model, data and
//! identities of `conformance/fixtures/`, and the six profiles of TST-2.4a with their tokens.
//!
//! The model of `conformance/fixtures/models/isolation/` reads the data of
//! `conformance/fixtures/data/isolation/`, published from the Mergus example `with_pii.json`
//! (TST-3.5). Without that example or the worker binary, the tests print one skip line, or fail
//! when `CI` is set.

#![allow(dead_code, reason = "each test uses a part of the helpers")]

pub mod exchanges;
pub mod identity;
pub mod lake;

use std::collections::BTreeSet;
use std::fs;
use std::net::SocketAddr;
use std::num::{NonZeroU32, NonZeroU64, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use accipiter_audit::{AuditLog, MasterKey, Sealing};
use accipiter_cache::{CacheKey, CacheSizes, ReplicaCache, SharedParts, SharedSettings};
use accipiter_catalog::SearchSettings;
use accipiter_core::interfaces::CurrentPublication;
use accipiter_core::{Components, DataComponents, QueryPath, RequestPath};
use accipiter_door_api::{
    AllowedOrigins, ApiDoorSettings, DoorSwitch, ResourceMetadata, Transport, start,
};
use accipiter_executor_duckdb::{
    LaneResources, PoolDeclaration, PoolExecutor, Recycling, WorkerPool,
};
use accipiter_limits::Limits;
use accipiter_ports::{
    Administrator, DeclaredFields, DiscoverSettings, IssuerId, ModelRegistry, ModelVersions,
    Subject,
};
use accipiter_ports::{
    ByteSize, CacheMonitor, Clock, Executor, PortFuture, SystemClock, SystemRandomness,
};
use accipiter_receipt::{ReceiptComponent, ReceiptKey, ReceiptSigner};
use accipiter_semantic::{DurableModelRegistry, SecondApprover};
use accipiter_session::{
    Publications, SessionService, SessionServices, SessionSettings, SessionTickets, TicketKey,
    TicketSettings,
};
use accipiter_storage::OwnerDigestKey;
use accipiter_storage::places::{Place, Places, WorkPlace};
use accipiter_storage::receipts::DurableReceipts;
use accipiter_storage::requests::DurableRequestStatuses;
use serde_json::{Value, json};

use crate::discover_support::{self, DiscoverSources};
use crate::session_pin_support::{
    Compatible, Directories, Ignored, NoKeys, Zones, block_on, limits, places,
};
use exchanges::{Answer, Call, send};
use lake::{Adoptions, DATA_SOURCE, ENVIRONMENT, Fixture, ISOLATION};

/// The Mergus commit of TST-3.5.
const MERGUS_COMMIT: &str = "9989f3944adb52786f3e6400269cd0a18324c770";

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
    0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44,
    0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44, 0x44,
];

/// The six profiles of TST-2.4a, by the name of their file under
/// `conformance/fixtures/identities/`: two readers with the same roles and another `region`, a
/// reader without access to `stock`, a reader of the second issuer with the `sub` of the first
/// reader, an auditor and an operator.
pub const PROFILES: [&str; 6] = [
    "reader-north",
    "reader-south",
    "reader-without-stock",
    "second-issuer-reader",
    "auditor",
    "operator",
];

/// The directory of the conformance fixtures.
fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../conformance/fixtures")
}

/// Present only outside CI; in CI a missing input fails.
fn present(path: PathBuf, what: &str) -> Option<PathBuf> {
    if path.exists() {
        return Some(path);
    }
    assert!(std::env::var_os("CI").is_none(), "{what} is absent");
    println!("skip: {what} is absent");
    None
}

/// The Mergus example manifest the publication is derived from.
fn example() -> Option<PathBuf> {
    present(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/upstream/mergus")
            .join(MERGUS_COMMIT)
            .join("schemas/mergus_manifest/v1/valid/with_pii.json"),
        "the Mergus example manifest (run `just upstream`)",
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

/// The model of `fixture`.
pub fn model(fixture: &Fixture) -> Vec<u8> {
    let path = format!("models/{}/model.yaml", fixture.name);
    fs::read(fixtures().join(path)).unwrap()
}

/// The model registry of the test, over its durable place.
type Registry = DurableModelRegistry<&'static Place>;

/// The registry, with the model of `fixture` registered and activated (ADM-3.1, ADM-3.4).
fn registry(
    places: &'static Places,
    fixture: &Fixture,
    publications: &Publications,
) -> Arc<Registry> {
    let registry = DurableModelRegistry::new(
        places.durable(),
        Arc::new(SystemClock::new()),
        SecondApprover::NotRequired,
    );
    let administrator = Administrator::new(
        IssuerId::new("dev".to_owned()).unwrap(),
        Subject::new("admin-1".to_owned()).unwrap(),
    );
    let state = publications.current();
    let content = model(fixture);
    block_on(async {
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
) -> Arc<dyn accipiter_core::interfaces::Sessions> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let settings = TicketSettings {
        resource: identity::RESOURCE.to_owned(),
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
fn executor(program: PathBuf, root: &Path) -> PoolExecutor {
    let declaration = declaration(program, root);
    let pool = WorkerPool::start(declaration, &Directories, Arc::new(SystemClock::new())).unwrap();
    PoolExecutor::new(Arc::new(pool), data_sources(), Arc::new(NoKeys))
}

/// The data sources of the replica.
pub fn data_sources() -> BTreeSet<String> {
    BTreeSet::from([DATA_SOURCE.to_owned()])
}

/// One worker process, prepared at start for the locations of `lake`.
pub fn declaration(program: PathBuf, root: &Path) -> PoolDeclaration {
    PoolDeclaration {
        program,
        workers: NonZeroUsize::MIN,
        resources: LaneResources::new(256 << 20, NonZeroU32::MIN, 64 << 20),
        temporary_root: root.join("temporary"),
        source_locations: vec![root.join("lake").to_string_lossy().into_owned()],
        recycling: Recycling::new(NonZeroU64::MAX, Duration::from_secs(3600)),
        cancel_grace: Duration::from_secs(5),
    }
}

/// The limits and the executors of a replica.
pub struct Lanes {
    pub limits: Limits,
    pub executors: Vec<Arc<dyn Executor>>,
}

/// What builds them from the program of the worker processes and the directory of the replica,
/// once its lake is published.
type LanesOf<'a> = &'a dyn Fn(PathBuf, &Path) -> Lanes;

/// The first stages, with the real validator, the test issuer and the second issuer.
fn first_stages() -> RequestPath {
    let (development, validator) = identity::identity(11);
    RequestPath::new(Components {
        clock: Arc::new(SystemClock::new()),
        randomness: Arc::new(SystemRandomness::new()),
        validator: Arc::new(validator),
        events: Arc::new(Ignored),
        development: Some(development),
    })
}

/// The audit log of the replica, started.
fn audit_log(places: &'static Places) -> Arc<AuditLog<&'static Place, SystemClock>> {
    let sealing = Sealing::new(
        MasterKey::new([0x5a; 32]),
        Arc::new(SystemRandomness::new()),
    );
    let audit = AuditLog::new(places.durable(), SystemClock::new(), sealing).unwrap();
    block_on(audit.start()).unwrap();
    Arc::new(audit)
}

/// `[discover]` with the fields searched by value of `fixture`.
fn searched(fixture: &Fixture) -> DiscoverSettings {
    let (fields, max_distinct) = fixture.searched;
    let fields = fields.iter().map(|&field| field.to_owned()).collect();
    DiscoverSettings {
        value_search_fields: DeclaredFields::new(fields).unwrap(),
        value_search_max_distinct: max_distinct,
        ..DiscoverSettings::default()
    }
}

/// The request path of the replica under `root`, with its `places`, over the real components.
fn query_path(
    root: &Path,
    places: &'static Places,
    fixture: &Fixture,
    example: &[u8],
    lanes: impl FnOnce() -> Lanes,
) -> QueryPath {
    let data = format!("data/{}/data.sql", fixture.name);
    let data = fs::read_to_string(fixtures().join(data)).unwrap();
    let (adoptions, publications) =
        lake::publish_and_adopt(root, places.durable(), fixture, &data, example);
    let registry = registry(places, fixture, &publications);
    let sessions = sessions(places, &publications, Arc::clone(&adoptions), &registry);
    let versions = Arc::clone(&registry) as _;
    let regeneration = crate::session_pin_support::regeneration(places, versions, adoptions);
    let audit = audit_log(places);
    let signer = ReceiptSigner::new(
        ReceiptKey::from_pkcs8(&RECEIPT_KEY).unwrap(),
        places.durable(),
        SystemClock::new(),
    );
    let owner = OwnerDigestKey::new(&[0x4f; 32]);
    let sources = DiscoverSources {
        versions: Arc::clone(&registry) as _,
        models: Arc::clone(&registry) as _,
        publication: Arc::clone(&publications) as _,
        audit: Arc::clone(&audit) as _,
        usage: SearchSettings::default().usage,
    };
    let (compiler, discover, _) = discover_support::over(sources, searched(fixture));
    let lanes = lanes();
    QueryPath::new(
        Arc::new(first_stages()),
        DataComponents {
            clock: Arc::new(SystemClock::new()),
            limits: Arc::new(lanes.limits),
            models: Arc::clone(&registry) as _,
            registry,
            publication: publications as Arc<dyn CurrentPublication>,
            compiler,
            discover,
            executors: lanes.executors,
            receipts: Arc::new(ReceiptComponent::new(signer)),
            audit,
            audit_reader: crate::session_pin_support::audit_reader(places),
            regeneration,
            kept_receipts: Arc::new(DurableReceipts::new(places.durable(), owner.clone())),
            statuses: Arc::new(DurableRequestStatuses::new(places.durable(), owner)),
            sessions,
            business_time_zone: "UTC".to_owned(),
            audit_retention_days: NonZeroU32::new(1825).unwrap(),
            readiness: Vec::new(),
            usage: Arc::new(crate::session_pin_support::NoUsage),
        },
    )
}

/// Starts the API door of `path` on a free port of the loopback interface, unencrypted, in a
/// thread of its own.
fn serve(path: QueryPath) -> SocketAddr {
    let settings = ApiDoorSettings {
        listen: "127.0.0.1:0".parse().unwrap(),
        allowed_origins: AllowedOrigins::new(Vec::new()).unwrap(),
        transport: Transport::Upstream {
            forwarded_for_header: None,
        },
        metadata: ResourceMetadata::new(identity::RESOURCE, &[], None).unwrap(),
    };
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async move {
            let door = start(DoorSwitch::On(settings), Arc::new(path))
                .await
                .unwrap()
                .unwrap();
            sender.send(door.local_address().unwrap()).unwrap();
            door.serve().await;
        });
    });
    receiver.recv_timeout(Duration::from_secs(30)).unwrap()
}

/// One profile of TST-2.4a: its name, its identity fixture and its access token.
pub struct Profile {
    pub name: &'static str,
    pub fixture: Value,
    pub token: String,
}

/// The replica of a test: its places, the address of its door and its six profiles.
pub struct Replica {
    pub root: PathBuf,
    pub places: &'static Places,
    pub address: SocketAddr,
    pub profiles: Vec<Profile>,
    /// Its result cache, which stores nothing unless the test turns it on (CCH-1.7).
    pub cache: Arc<ReplicaCache>,
}

/// The cache of a replica.
#[derive(Clone, Copy)]
enum Cached {
    /// None.
    Off,
    /// In its memory, of 64 MiB.
    Memory,
    /// As [`Cached::Memory`], and in the shared tier of this work place.
    Shared(&'static WorkPlace),
}

/// Nobody records an entry that does not verify.
struct Unheard;

impl CacheMonitor for Unheard {
    fn entry_corrupt(&self) -> PortFuture<'_, ()> {
        Box::pin(std::future::ready(()))
    }
}

/// The cache `cached`.
fn result_cache(cached: Cached) -> Arc<ReplicaCache> {
    let clock = Arc::new(SystemClock::new());
    let sizes = CacheSizes {
        max_entry: ByteSize::new(1 << 20),
        max_memory: ByteSize::new(64 << 20),
    };
    let work = match cached {
        Cached::Off => return Arc::new(ReplicaCache::off(clock)),
        Cached::Memory => return Arc::new(ReplicaCache::new(sizes, clock)),
        Cached::Shared(work) => work,
    };
    // The limits are wide: a loaded machine is not a store that fails.
    let settings = SharedSettings {
        max_bytes: ByteSize::new(64 << 20),
        max_entries: 1_000,
        lookup_timeout: Duration::from_secs(10),
        read_timeout: Duration::from_secs(10),
    };
    let parts = SharedParts {
        store: Arc::new(work),
        key: CacheKey::new(&[0x43; 32]).unwrap(),
        clock,
        randomness: Arc::new(SystemRandomness::new()),
        monitor: Arc::new(Unheard),
        engine_versions: Vec::new(),
    };
    Arc::new(ReplicaCache::with_shared(sizes, settings, parts))
}

/// The lane `screen` alone, with the requests of `fixture` and one worker process.
fn one_lane(fixture: &Fixture) -> impl Fn(PathBuf, &Path) -> Lanes {
    let requests = fixture.requests;
    move |program, root| Lanes {
        limits: limits(requests),
        executors: vec![Arc::new(executor(program, root))],
    }
}

impl Replica {
    /// The replica of the test `test`; `None` when an upstream input is absent outside CI.
    pub fn start(test: &str) -> Option<Self> {
        Self::start_with(test, &ISOLATION)
    }

    /// The replica of the test `test` over `fixture`, without a cache.
    pub fn start_with(test: &str, fixture: &Fixture) -> Option<Self> {
        Self::start_over(test, fixture, Cached::Off, &one_lane(fixture))
    }

    /// As [`Self::start_with`], with the cache on.
    pub fn start_cached(test: &str, fixture: &Fixture) -> Option<Self> {
        Self::start_over(test, fixture, Cached::Memory, &one_lane(fixture))
    }

    /// As [`Self::start_cached`], with the limits and the executors of `lanes`.
    pub fn start_lanes(test: &str, fixture: &Fixture, lanes: LanesOf<'_>) -> Option<Self> {
        Self::start_over(test, fixture, Cached::Memory, lanes)
    }

    /// As [`Self::start_cached`], with the shared tier in `work`.
    pub fn start_shared(test: &str, fixture: &Fixture, work: &'static WorkPlace) -> Option<Self> {
        Self::start_over(test, fixture, Cached::Shared(work), &one_lane(fixture))
    }

    fn start_over(
        test: &str,
        fixture: &Fixture,
        cached: Cached,
        lanes: LanesOf<'_>,
    ) -> Option<Self> {
        let (Some(example), Some(program)) = (example(), worker_program()) else {
            return None;
        };
        let root = std::env::temp_dir().join(format!("accipiter-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let places = places(&root);
        let example = fs::read(example).unwrap();
        let lanes = || lanes(program, &root);
        let path = query_path(&root, places, fixture, &example, lanes);
        let cache = result_cache(cached);
        let address = serve(path.with_cache(Arc::clone(&cache) as _));
        let profiles = PROFILES.iter().map(|name| profile(address, name)).collect();
        Some(Self {
            root,
            places,
            address,
            profiles,
            cache,
        })
    }

    /// The profile `name`.
    pub fn profile(&self, name: &str) -> &Profile {
        self.profiles
            .iter()
            .find(|profile| profile.name == name)
            .unwrap()
    }

    /// A token of `subject` with these scopes, the role `analyst` and the attribute `region`.
    pub fn token(&self, subject: &str, scopes: &[&str], region: &str) -> String {
        self.token_with_roles(subject, scopes, &["analyst"], region)
    }

    /// As [`Self::token`], with `roles`.
    pub fn token_with_roles(
        &self,
        subject: &str,
        scopes: &[&str],
        roles: &[&str],
        region: &str,
    ) -> String {
        let identity = json!({"subject": subject, "scopes": scopes, "roles": roles,
                              "attributes": {"region": region}});
        development_token(self.address, &identity)
    }

    /// Sends `call`.
    pub fn send(&self, call: &Call<'_>) -> Answer {
        send(self.address, call)
    }
}

impl Drop for Replica {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// An access token of the test issuer of the replica at `address`, through `POST /dev/token`
/// (IDN-12.7).
fn development_token(address: SocketAddr, identity: &Value) -> String {
    let body = json!({"subject": identity["subject"], "scopes": identity["scopes"],
                      "roles": identity["roles"], "attributes": identity["attributes"]});
    let body = body.to_string();
    let answer = send(
        address,
        &Call::new("POST", "/dev/token", None).with_body(&body),
    );
    assert_eq!(answer.status, 200, "{identity}: {}", answer.text());
    answer.json()["access_token"].as_str().unwrap().to_owned()
}

/// The profile `name`, with a token of its issuer: the test issuer of the replica at `address`
/// through `POST /dev/token` (IDN-12.7), or the second issuer.
fn profile(address: SocketAddr, name: &'static str) -> Profile {
    let path = fixtures().join(format!("identities/{name}.json"));
    let fixture: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let token = if fixture["issuer"] == "dev" {
        development_token(address, &fixture)
    } else {
        identity::partner_token(&fixture)
    };
    Profile {
        name,
        fixture,
        token,
    }
}

/// The question of the total amount of the orders, in `format`, with the members `extra`.
pub fn question(metric: &str, format: &str, extra: &str) -> String {
    format!(
        r#"{{"contract": "accipiter.request", "contract_version": "1.0.0",
            "query": {{"metrics": [{{"metric": "{metric}", "alias": "{metric}"}}]}},
            "result_format": "{format}"{extra}}}"#
    )
}
