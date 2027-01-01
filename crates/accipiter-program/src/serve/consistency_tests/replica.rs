//! One replica of a consistency case, wired as [`super::super::data::data_components`] wires
//! it, from the same configuration text and the same production functions, over the real
//! stores: the audit log, the model registry, the adopter of the publications, the receipt key,
//! the list of time zones, the `DuckDB` worker processes and the session component.
//!
//! Two things differ from `serve`, both so that the test drives the reads of the pointer
//! (SES-6.1): every component that takes the injected clock takes the replica's own
//! [`TestClock`], and the adopter is kept by the test, which calls
//! [`Adopter::read_when_due`] after it advances that clock, instead of being handed to
//! [`Adopter::watch`], which would read on a timer of wall time.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use accipiter_audit::{AuditLog, MasterKey, Sealing};
use accipiter_contracts::RequestId;
use accipiter_contracts::common::Door;
use accipiter_core::interfaces::{ActiveModels, AuditReader, AuditTrail, CurrentPublication};
use accipiter_core::{Clock, DataComponents, QueryPath, Regeneration, RequestPath, SystemClock};
use accipiter_identity::{ComparedIssuers, IdentitySettings};
use accipiter_ports::{ModelVersions, ObjectStore, TestClock};
use accipiter_semantic::DurableModelRegistry;
use accipiter_session::{AdoptionList, Publications};
use accipiter_storage::places::{Place, Places};
use accipiter_storage::receipts::DurableReceipts;
use accipiter_storage::secrets::SecretReader;
use serde_json::Value;

use super::super::cache::{CacheParts, KeptCache, PurgeReadings, shared_key};
use super::super::clock::ReplicaClock;
use super::super::components;
use super::super::data::{
    DataInputs, offered, readiness, receipts, second_approver, started_audit,
};
use super::super::discover::DiscoverSources;
use super::super::installation::{DiscoverInputs, discovered};
use super::super::jobs::Kept;
use super::super::limits::limits;
use super::super::pool::{executors, time_zones};
use super::super::publication::{Adopter, AdoptionServices, AdoptionSource, Catalog, open_catalog};
use super::super::quota::start_quota;
use super::super::secrets::owner_digest_key;
use super::super::sessions::{SessionInputs, SessionSources, session_service};
use super::super::usage::start_usage;
use crate::configuration::{
    CacheConfiguration, Configuration, MergusSettings, SessionConfiguration, StartupSettings,
};

/// The adopter of a replica, over the durable place and the Mergus catalog.
pub(super) type ReplicaAdopter = Adopter<&'static Place, &'static Catalog>;

/// The audit log of a replica.
type ReplicaAudit = AuditLog<&'static Place, ReplicaClock>;

/// A running replica of a case.
pub(super) struct Replica {
    /// The injected clock of the replica, which the test advances.
    pub(super) clock: Arc<TestClock>,
    /// `sessions.publication_poll_seconds`: how far the test advances the clock for a read.
    pub(super) interval: Duration,
    /// The readings of the marks of the purges, driven by the test.
    pub(super) purges: PurgeReadings,
    /// The adoption of the publications, driven by the test.
    pub(super) adopter: Arc<ReplicaAdopter>,
    /// The request path.
    pub(super) path: Arc<QueryPath>,
    pub(super) places: &'static Places,
    audit: Arc<ReplicaAudit>,
}

/// The components the first adoption needs, built in the order of `data_components`: the
/// audit log and the model registry come before it (SES-6.2, SES-6.4).
struct Adoption {
    audit: Arc<ReplicaAudit>,
    registry: Arc<DurableModelRegistry<&'static Place>>,
    publications: Arc<Publications>,
    adopter: Arc<ReplicaAdopter>,
    purges: PurgeReadings,
    cache: KeptCache,
}

impl Adoption {
    /// The audit log and the registry over `places`, and the adopter of what `catalog` holds
    /// for `mergus`, which has adopted once, as at the start of `serve`.
    async fn first(
        places: &'static Places,
        catalog: &'static Catalog,
        mergus: &MergusSettings,
        (startup, cache): (&StartupSettings, &CacheConfiguration),
        clock: &Arc<dyn Clock>,
    ) -> Self {
        let durable = places.durable();
        let environment = mergus.environment.clone();
        let source = AdoptionSource {
            catalog,
            environment,
        };
        let interval = mergus.poll_interval;
        let cache = KeptCache::new(cache, durable, Some(&source), interval, clock);
        let sealing = Sealing::new(
            MasterKey::new([0x5a; 32]),
            Arc::new(accipiter_core::SystemRandomness::new()),
        );
        let audit = started_audit(durable, sealing).await.unwrap();
        let registry = Arc::new(DurableModelRegistry::new(
            durable,
            Arc::clone(clock),
            second_approver(startup),
        ));
        let publications = Arc::new(Publications::new());
        let services = AdoptionServices {
            models: Arc::clone(&registry) as Arc<dyn ActiveModels>,
            audit: Arc::clone(&audit) as Arc<dyn AuditTrail>,
            cache: cache.watch(),
            clock: Arc::clone(clock),
        };
        let list = AdoptionList::new(durable, catalog, mergus.environment.clone());
        let adopter = Arc::new(Adopter::new(
            list,
            Arc::clone(&publications),
            mergus.poll_interval,
            services,
        ));
        let purges = cache.purges(interval, clock);
        purges.read_when_due().await;
        if mergus.catalog.is_some() {
            adopter.read().await;
        }
        Self {
            audit,
            registry,
            publications,
            adopter,
            purges,
            cache,
        }
    }

    /// The reader of the audit log, with the master key of the tests, and what the detailed
    /// levels of a receipt read, as `data_components` builds them (RCP-5.2a).
    fn reading(
        &self,
        inputs: &DataInputs<'_>,
        catalog: &'static Catalog,
    ) -> (Arc<dyn AuditReader>, Regeneration) {
        let sealing = Sealing::new(
            MasterKey::new([0x5a; 32]),
            Arc::new(accipiter_core::SystemRandomness::new()),
        );
        let interval = accipiter_audit::SealSettings::default().interval();
        let (reader, history) = crate::serve::audit::reader(
            inputs.places,
            interval,
            Vec::new(),
            sealing,
            inputs.clock.shared(),
        );
        let regeneration =
            crate::serve::audit::regeneration(inputs, catalog, &self.registry, history);
        (reader, regeneration)
    }

    /// The components of the data request path over `inputs`, in the order of
    /// `data_components` after the first adoption, and what the cache in front of them works with.
    async fn data(
        &self,
        (inputs, catalog): (DataInputs<'_>, &'static Catalog),
        clock: &Arc<dyn Clock>,
    ) -> (DataComponents, CacheParts, Kept) {
        let durable = inputs.places.durable();
        let (receipts, mut keys) = receipts(&inputs).unwrap();
        let owner_key = owner_digest_key(inputs.secrets, inputs.startup, &mut keys).unwrap();
        let cache_key = shared_key(&inputs.cache, inputs.secrets, &mut keys).unwrap();
        let kept = Kept::start(&inputs, &owner_key, &mut keys, clock).unwrap();
        let time_zones = time_zones(&inputs, clock).await;
        let executors = executors(&inputs, clock).unwrap();
        let readiness = readiness(Arc::clone(&self.audit) as _, durable, executors.ready);
        let sources = SessionSources {
            places: inputs.places,
            secrets: inputs.secrets,
            keys,
            publications: Arc::clone(&self.publications),
            catalog,
            models: Arc::clone(&self.registry) as Arc<dyn ActiveModels>,
            versions: Arc::clone(&self.registry) as Arc<dyn ModelVersions>,
            time_zones,
            clock: Arc::clone(clock),
        };
        let (settings, startup) = (inputs.limits.clone(), inputs.startup);
        let (audit_reader, regeneration) = self.reading(&inputs, catalog);
        let usage = start_usage(inputs.places, clock, &self.audit);
        let discover = DiscoverSources::of(&inputs, &self.registry, &self.audit, usage.clone());
        let (compiler, discover) = discovered(&inputs, discover);
        let (shared, _) = start_quota(inputs.places, clock, &self.audit, &owner_key, startup).await;
        let components = DataComponents {
            clock: Arc::clone(clock),
            limits: limits(&settings, shared, clock, Arc::clone(&self.audit) as _).0,
            models: Arc::clone(&self.registry) as Arc<dyn ActiveModels>,
            registry: Arc::clone(&self.registry) as _,
            publication: Arc::clone(&self.publications) as Arc<dyn CurrentPublication>,
            compiler,
            discover,
            executors: offered(&executors.lanes),
            receipts,
            audit: Arc::clone(&self.audit) as _,
            audit_reader,
            regeneration,
            kept_receipts: Arc::new(DurableReceipts::new(durable, owner_key)),
            statuses: kept.statuses(),
            sessions: session_service(inputs.sessions, sources).await.unwrap(),
            business_time_zone: startup.business_time_zone.clone(),
            audit_retention_days: startup.audit_retention_days,
            readiness,
            usage,
        };
        let parts = CacheParts::new(&components, inputs.places.work(), cache_key);
        (components, parts, kept)
    }
}

/// What the sessions of a replica take from its configuration.
fn session_inputs(
    configuration: SessionConfiguration,
    identity: &IdentitySettings,
    mergus: &MergusSettings,
    startup: &StartupSettings,
) -> SessionInputs {
    SessionInputs {
        configuration,
        resource: identity.resource().to_owned(),
        environment: mergus.environment.clone(),
        business_time_zone: startup.business_time_zone.clone(),
    }
}

/// The clock of a replica, which starts at the time of the machine, and the same one as the
/// components take it.
fn clocks() -> (Arc<TestClock>, Arc<dyn Clock>) {
    let clock = Arc::new(TestClock::new(SystemClock::new().now_utc()));
    (Arc::clone(&clock), clock)
}

/// The request path over `data` for the users of `identity`.
fn path_of(identity: IdentitySettings, secrets: &SecretReader, data: DataComponents) -> QueryPath {
    let first_stages = components(identity, secrets, &ReplicaClock::system()).unwrap();
    QueryPath::new(Arc::new(RequestPath::new(first_stages)), data)
}

impl Replica {
    /// Starts the replica of `configuration`, with the worker binary `worker`: its first
    /// adoption runs before it serves, as at the start of `serve` (SES-6.2).
    pub(super) async fn start(configuration: Configuration, worker: PathBuf) -> Self {
        Self::start_with(configuration, worker, |_| {}).await
    }

    /// The same, once `change` changed what it keeps of its requests, such as its jobs.
    pub(super) async fn start_with(
        configuration: Configuration,
        worker: PathBuf,
        change: impl FnOnce(&mut Kept),
    ) -> Self {
        let (clock, injected) = clocks();
        let Configuration {
            identity,
            secrets_directory,
            limits,
            executor,
            startup,
            sessions,
            mergus,
            discover,
            cache,
            kept,
            ..
        } = configuration;
        let secrets = SecretReader::open(secrets_directory.unwrap()).unwrap();
        let places = open_places(&startup.storage, &secrets).await;
        let catalog = catalog(&mergus, &secrets);
        let adoption =
            Adoption::first(places, catalog, &mergus, (&startup, &cache), &injected).await;
        let inputs = DataInputs {
            clock: ReplicaClock::system(),
            startup: &startup,
            limits,
            executor,
            places,
            secrets: &secrets,
            publications: Arc::clone(&adoption.publications),
            adoption: None,
            poll_interval: mergus.poll_interval,
            worker,
            sessions: session_inputs(sessions, &identity, &mergus, &startup),
            issuers: ComparedIssuers::of(&identity).unwrap(),
            discover: DiscoverInputs::new(discover, vec![Door::Api]),
            cache,
            kept,
        };
        let (data, parts, mut kept) = adoption.data((inputs, catalog), &injected).await;
        change(&mut kept);
        let path = (adoption.cache).serve(path_of(identity, &secrets, data), parts);
        Self {
            clock,
            interval: mergus.poll_interval,
            purges: adoption.purges,
            adopter: adoption.adopter,
            path: Arc::new(kept.serve(path)),
            places,
            audit: adoption.audit,
        }
    }

    /// The `asked.action` of every `system` record of the replica's audit chain after its
    /// start-up record, in chain order (AUD-3.5).
    pub(super) async fn system_actions(&self) -> Vec<String> {
        let mut actions = Vec::new();
        for record in self.records().await {
            let action = record["asked"]["action"].as_str().unwrap_or_default();
            if record["kind"] == "system" && action != "startup" {
                actions.push(action.to_owned());
            }
        }
        actions
    }

    /// How many executions of the request `request_id` the replica started (REC-1.5).
    pub(super) async fn starts(&self, request_id: RequestId) -> usize {
        let records = self.records().await;
        let request_id = request_id.to_string();
        let is_start = |record: &&Value| {
            record["request_id"] == request_id.as_str() && record["phase"] == "start"
        };
        records.iter().filter(is_start).count()
    }

    /// Every record of the replica's audit chain, in chain order. Each object is a group
    /// (AUD-6.5).
    async fn records(&self) -> Vec<Value> {
        let durable = self.places.durable();
        let prefix = self.audit.chain_prefix().unwrap();
        let mut entries = ObjectStore::list(durable, Some(&prefix)).await.unwrap();
        entries.sort_by_key(|entry| sequence(entry.key.as_str()));
        let mut records = Vec::new();
        for entry in entries {
            let stored = ObjectStore::read(durable, &entry.key)
                .await
                .unwrap()
                .unwrap();
            records.extend(serde_json::from_slice::<Vec<Value>>(&stored.bytes).unwrap());
        }
        records
    }
}

/// The sequence number of the first record of the audit object at `key`,
/// `audit/<chain_id>/<seq>.json`.
fn sequence(key: &str) -> u64 {
    let name = key.rsplit('/').next().unwrap();
    name.trim_end_matches(".json").parse().unwrap()
}

/// The places of `storage`, kept for as long as the test process runs, as `serve` keeps them.
async fn open_places(
    storage: &accipiter_storage::places::StorageDeclaration,
    secrets: &SecretReader,
) -> &'static Places {
    let places = Places::open(storage, secrets, Arc::new(SystemClock::new()))
        .await
        .unwrap();
    Box::leak(Box::new(places))
}

/// The Mergus catalog of `mergus`, opened as `serve` opens it, and kept; without one, the
/// catalog `serve` gives the sessions (ADM-10.13).
fn catalog(mergus: &MergusSettings, secrets: &SecretReader) -> &'static Catalog {
    let Some(declared) = &mergus.catalog else {
        return Box::leak(Box::new(Catalog::Unreachable));
    };
    let catalog = open_catalog(declared, secrets, Arc::new(SystemClock::new())).unwrap();
    assert!(
        !matches!(catalog, Catalog::Unreachable),
        "the catalog opens"
    );
    Box::leak(Box::new(catalog))
}
