//! The real components of the data request path, wired into the core (ENG-2.2): the limits,
//! the model registry, the adopted publication, the compiler, the `DuckDB` worker processes,
//! the receipt component, the audit log, the kept receipts and the statuses of the requests, all
//! over the declared places (OPS-1.1, OPS-2, API-4.2, API-6). The audit log and the model
//! registry come first, so that the first adoption validates the active model and records its
//! failure (SES-6.2, SES-6.4); the changes of the issuers are recorded right after the start-up
//! record of the audit log (AUD-3.6). The executor and the receipts read the publication each request
//! pinned, whichever adopted publication it is (EXD-4.8, REC-5.4); the worker processes start
//! prepared for the publication adopted at start-up. The list of time zones is read from a worker process before the worker processes
//! of the lane start, whether or not a publication was adopted (SES-3.3). The sealer of the audit
//! log comes with them, and runs in the background from the moment it is built (AUD-7.1), and so
//! does the expiry of the audit log (AUD-9.7); the reader of the audit log reads the durable and
//! seals places (AUD-8).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use accipiter_audit::{AuditLog, GroupCommit, MasterKey, Sealer, Sealing, SystemWait};
use accipiter_core::interfaces::{
    ActiveModels, AuditReader, AuditTrail, CurrentPublication, Executor, PortFuture,
    ReadinessProbe, ReceiptIssuer, RequestHistory,
};
use accipiter_core::{
    Clock, DataComponents, QueryPath, RequestPath, SystemClock, SystemRandomness,
};
use accipiter_door_api::{DoorError, DoorSwitch, start};
use accipiter_executor_duckdb::{
    ExecutorMode, ExecutorSettings, LaneResources, PoolDeclaration, PoolExecutor, Publication,
    SecretText, SourceKeys, TimeZoneReading, WorkerPool, read_time_zone_names,
};
use accipiter_identity::ComparedIssuers;
use accipiter_limits::{LaneLimits, Limits};
use accipiter_ports::{ModelVersions, TimeZoneNames, TimeZonesUnavailable};
use accipiter_receipt::{ReceiptComponent, ReceiptKey, ReceiptSigner, record_revocations};
use accipiter_semantic::{DurableModelRegistry, SecondApprover};
use accipiter_session::Publications;
use accipiter_storage::places::{
    AuditProtection, Place, Places, StorageCode, check_single_replica, probe_conditional_writes,
};
use accipiter_storage::receipts::DurableReceipts;
use accipiter_storage::requests::DurableRequestStatuses;
use accipiter_storage::secrets::SecretReader;
use accipiter_storage::{OwnerDigestKey, PlatformDirectoryCheck, StoreReadiness};

use super::cache::{check_shared_key, replica_cache};
use super::installation::{DiscoverInputs, discovered};
use super::issuers::{ClaimTime, record_issuer_changes};
use super::keys::{RECEIPT_SIGNING_KEY, ReadKeys};
use super::publication::{AdoptionServices, AdoptionSource, Catalog, adopt};
use super::secrets::{failure, owner_digest_key, seal_key};
use super::sessions::{SessionInputs, SessionSources, session_service};
use super::stop::Serving;
use super::time_zones::ReadOnceTimeZones;
use super::{ServeFailure, tls};
use crate::configuration::{CacheConfiguration, StartupSettings};
use crate::telemetry::metrics::SealingMetrics;

/// The sealer of the audit log of the replica, over the seals place (AUD-7.3).
pub type ReplicaSealer = Sealer<&'static Place, SystemClock, SystemWait, &'static Place>;

/// The components of the data request path, and what a stop closes after its requests: the
/// executor over the worker processes, if any, and the sealer of the audit log (ADM-10.3).
pub struct DataPath {
    /// The components the core calls.
    pub components: DataComponents,
    /// The executor over the worker processes.
    pub workers: Option<Arc<PoolExecutor>>,
    /// The sealer of the audit log.
    pub sealer: Arc<ReplicaSealer>,
}

/// What the data request path is built from.
pub struct DataInputs<'a> {
    /// The start-up settings of the configuration.
    pub startup: &'a StartupSettings,
    /// The limits of the one lane.
    pub limits: LaneLimits,
    /// The settings of the `DuckDB` executor.
    pub executor: ExecutorSettings,
    /// The opened places, kept for as long as the program serves.
    pub places: &'static Places,
    /// The secrets directory.
    pub secrets: &'a SecretReader,
    /// The publication offered, shared with the request path (SES-6.2, SES-6.5).
    pub publications: Arc<Publications>,
    /// Where publications are adopted from, at start-up and then periodically (SES-6.1); `None`
    /// keeps the publication of `publications` as it is.
    pub adoption: Option<AdoptionSource>,
    /// The `accipiter-worker` binary (OPS-1.1).
    pub worker: PathBuf,
    /// What the session component is built from (SES-2.9, SES-3).
    pub sessions: SessionInputs,
    /// The compared fields of the declared issuers, whose changes are recorded (AUD-3.6).
    pub issuers: ComparedIssuers,
    /// What the discover functions take from the configuration (DIS-1.9, DIS-7.1).
    pub discover: DiscoverInputs,
    /// The result cache (CCH-11.1).
    pub cache: CacheConfiguration,
}

/// Opens the places of `startup`, kept for as long as the program runs (OPS-1.2): the check that
/// a local place serves one replica (OPS-2.9), the places with the lock of each local one
/// (OPS-2.1, OPS-2.9), the probe of conditional writes (OPS-2.3), then the start-up log line of
/// the protection of the audit log (OPS-2.13).
///
/// # Errors
///
/// [`ServeFailure::Storage`] with the code of the first check that fails.
pub async fn open_places(
    startup: &StartupSettings,
    secrets: &SecretReader,
) -> Result<&'static Places, ServeFailure> {
    check_single_replica(&startup.storage, startup.expected_replicas)?;
    let places = Places::open(&startup.storage, secrets, Arc::new(SystemClock::new())).await?;
    probe_conditional_writes(
        places.durable(),
        &SystemClock::new(),
        &SystemRandomness::new(),
    )
    .await?;
    log_audit_protection(AuditProtection::of(&startup.storage));
    Ok(Box::leak(Box::new(places)))
}

/// Writes the start-up log line of the protection of the audit log: its name and what it guards
/// against (OPS-2.13).
pub fn log_audit_protection(protection: AuditProtection) {
    tracing::info!(
        audit_protection = protection.name(),
        "audit log protection {}: {}",
        protection.name(),
        protection.guards_against()
    );
}

/// The components of the data request path over `inputs`, with the sealer of the audit log,
/// which runs in the background from the moment it is built (AUD-7.1).
///
/// # Errors
///
/// [`ServeFailure`] when the receipt key or the seal key cannot be read, the audit log cannot
/// start, its forwarding
/// cannot start or the worker processes cannot start.
pub async fn data_components(mut inputs: DataInputs<'_>) -> Result<DataPath, ServeFailure> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let durable = inputs.places.durable();
    let audit = forwarded_audit(&inputs).await?;
    let registry = model_registry(&inputs, &clock);
    let catalog = adopt_from(&mut inputs, adoption_services(&registry, &audit, &clock)).await;
    let ((receipts, keys, sealer, owner_key), (audit_reader, history)) =
        audit_tasks(&inputs, &audit).await?;
    let time_zones = time_zones(&inputs, &clock).await;
    let (executor, pool) = executors(&inputs, &clock)?;
    let sources = SessionSources {
        places: inputs.places,
        secrets: inputs.secrets,
        keys,
        publications: Arc::clone(&inputs.publications),
        catalog,
        models: Arc::clone(&registry) as Arc<dyn ActiveModels>,
        versions: Arc::clone(&registry) as Arc<dyn ModelVersions>,
        time_zones,
        clock: Arc::clone(&clock),
    };
    let regeneration = super::audit::regeneration(&inputs, catalog, &registry, history);
    let (compiler, discover) = discovered(&inputs, &registry);
    let sessions = session_service(inputs.sessions, sources).await?;
    let components = DataComponents {
        clock: Arc::clone(&clock),
        limits: Arc::new(Limits::new(inputs.limits, Arc::clone(&clock))),
        models: Arc::clone(&registry) as Arc<dyn ActiveModels>,
        registry,
        publication: Arc::clone(&inputs.publications) as Arc<dyn CurrentPublication>,
        compiler,
        discover,
        executors: offered(executor.as_ref()),
        receipts,
        kept_receipts: Arc::new(DurableReceipts::new(durable, owner_key.clone())),
        statuses: Arc::new(DurableRequestStatuses::new(durable, owner_key)),
        sessions,
        business_time_zone: inputs.startup.business_time_zone.clone(),
        audit_retention_days: inputs.startup.audit_retention_days,
        readiness: readiness(Arc::clone(&audit) as _, durable, pool),
        audit_reader,
        regeneration,
        audit,
    };
    Ok(DataPath {
        components,
        workers: executor,
        sealer,
    })
}

/// What the adoption of a publication calls: the active model, validated against it, the audit
/// log and the clock (SES-6.2, SES-6.4).
fn adoption_services(
    registry: &Arc<DurableModelRegistry<&'static Place>>,
    audit: &Arc<AuditLog<&'static Place, SystemClock>>,
    clock: &Arc<dyn Clock>,
) -> AdoptionServices {
    AdoptionServices {
        models: Arc::clone(registry) as Arc<dyn ActiveModels>,
        audit: Arc::clone(audit) as Arc<dyn AuditTrail>,
        clock: Arc::clone(clock),
    }
}

/// `executor` as the core calls it: one executor, or none.
fn offered(executor: Option<&Arc<PoolExecutor>>) -> Vec<Arc<dyn Executor>> {
    let offered = executor.map(|executor| Arc::clone(executor) as _);
    offered.into_iter().collect()
}

/// The reader of the audit log of `inputs`, with the copy of the seals and the time-stamp
/// services it verifies (AUD-8.3a, OPS-2.12, AUD-7.8), and the same reader as the history of
/// the kept requests, decrypting with the master key `audit.sealed_key` (AUD-5.3).
///
/// # Errors
///
/// [`ServeFailure`] when the certificate of a service or the master key cannot be read.
fn audit_reader(inputs: &DataInputs<'_>) -> Result<Readers, ServeFailure> {
    let startup = inputs.startup;
    let services = super::timestamps::declared_services(&startup.audit_timestamps, inputs.secrets)?;
    let sealing = audit_sealing(inputs.secrets, startup)?;
    Ok(super::audit::reader(
        inputs.places,
        startup.audit_seals.interval(),
        services,
        sealing,
    ))
}

/// The reader of the audit log, and the same reader as the history of the kept requests.
type Readers = (Arc<dyn AuditReader>, Arc<dyn RequestHistory>);

/// The door over `first_stages` and the data components of `inputs`, with what its stop closes.
pub(super) async fn start_door(
    door: DoorSwitch,
    first_stages: Arc<RequestPath>,
    inputs: DataInputs<'_>,
) -> Result<Serving, ServeFailure> {
    let cache = inputs.cache.clone();
    let DataPath {
        components,
        workers,
        sealer,
    } = data_components(inputs).await?;
    let cache = replica_cache(&cache, &components.clock);
    let path = Arc::new(QueryPath::new(first_stages, components).with_cache(cache));
    let door = start(door, Arc::clone(&path))
        .await
        .map_err(|error| match error {
            DoorError::Tls(error) => tls::failure(error),
            DoorError::Listen(_) => ServeFailure::Listen,
        })?;
    Ok(Serving {
        door,
        path,
        workers,
        sealer,
    })
}

/// Adopts the publication of `inputs` with `services`, as [`adopt`] does, over the durable place.
async fn adopt_from(inputs: &mut DataInputs<'_>, services: AdoptionServices) -> &'static Catalog {
    let adoption = inputs.adoption.take();
    adopt(
        inputs.places.durable(),
        adoption,
        &inputs.publications,
        services,
    )
    .await
}

/// The signers of [`signers`], once the expiry of `audit` started too (AUD-9.7), and the
/// reader of the audit log.
///
/// # Errors
///
/// As [`signers`] and [`audit_reader`].
async fn audit_tasks(
    inputs: &DataInputs<'_>,
    audit: &Arc<AuditLog<&'static Place, SystemClock>>,
) -> Result<(Signers, Readers), ServeFailure> {
    let signers = signers(inputs, audit).await?;
    let reader = audit_reader(inputs)?;
    super::audit::start_expiry(
        inputs.places,
        Arc::clone(audit) as Arc<dyn AuditTrail>,
        audit.chain_id().to_string(),
        inputs.startup.audit_retention_days,
    );
    Ok((signers, reader))
}

/// The receipt component, the keys read so far, the sealer of the audit log and the owner digest
/// key.
type Signers = (
    Arc<dyn ReceiptIssuer>,
    ReadKeys,
    Arc<ReplicaSealer>,
    OwnerDigestKey,
);

/// The receipt component, the keys read so far, and the sealer of `audit`, which signs with
/// `audit.seal_signing_key` (AUD-7.2), stores in the seals place (AUD-7.3), reports to the
/// metrics (OPS-5.7) and runs from now (AUD-7.1), followed by the time stamps and the copy of
/// its seals (AUD-7.5, OPS-2.12), and the owner digest key (OPS-2.14a). No two uses share a key
/// (OPS-4.3a). The public seal key is written to the seals place first (AUD-8.3b). The
/// revocations of `[[receipts.revoked]]` are written to the durable place, each only if absent,
/// before the door listens (RCP-4.6a).
///
/// # Errors
///
/// [`ServeFailure`] when a key cannot be read, two uses have the same key, or a revocation cannot
/// be written.
async fn signers(
    inputs: &DataInputs<'_>,
    audit: &Arc<AuditLog<&'static Place, SystemClock>>,
) -> Result<Signers, ServeFailure> {
    let (receipts, mut keys) = receipts(inputs)?;
    record_revocations(inputs.places.durable(), &inputs.startup.revocations)
        .await
        .map_err(|error| ServeFailure::Storage(StorageCode::Client(error.code())))?;
    let key = seal_key(inputs.secrets, &inputs.startup.seal_key, &mut keys)?;
    super::audit::publish_key(inputs.places, &key).await;
    let (seals, settings) = (inputs.places.seals(), inputs.startup.audit_seals);
    let monitor = Arc::new(SealingMetrics);
    let authorities =
        super::timestamps::authorities(&inputs.startup.audit_timestamps, inputs.secrets)?;
    let sealer = Sealer::start(Arc::clone(audit), seals, key, settings, monitor)
        .map_err(|_| ServeFailure::AuditUnavailable)?;
    super::timestamps::start_follower(audit, inputs.places, &sealer, authorities)?;
    let owner_key = owner_digest_key(inputs.secrets, inputs.startup, &mut keys)?;
    check_shared_key(&inputs.cache, inputs.secrets, &mut keys)?;
    Ok((receipts, keys, sealer, owner_key))
}

/// What the audit log seals with: the master key of `audit.sealed_key`, read from `secrets` as an
/// encryption key of exactly 32 bytes, and the randomness of the system (AUD-5.2a, OPS-4.1a,
/// ENG-4.2).
///
/// # Errors
///
/// [`ServeFailure::SecretInvalid`] when the secret is missing or is not 32 bytes, which stops the
/// start with `ACC_OPS_SECRET_INVALID` naming no content (AUD-5.2a).
pub(super) fn audit_sealing(
    secrets: &SecretReader,
    startup: &StartupSettings,
) -> Result<Sealing, ServeFailure> {
    let key = secrets
        .encryption_key(&startup.audit_sealed_key)
        .map_err(|error| failure(&error))?;
    let master = MasterKey::from_bytes(key.as_bytes()).ok_or(ServeFailure::SecretInvalid)?;
    Ok(Sealing::new(master, Arc::new(SystemRandomness::new())))
}

/// The audit log of `inputs`, started with its group commit and its master key (AUD-5.2a,
/// AUD-6.3), with the changes of the issuers recorded right after its start-up record (AUD-3.6),
/// and forwarded to the security system when `[audit.forward]` is configured
/// (AUD-8.6).
///
/// # Errors
///
/// [`ServeFailure::SecretInvalid`] when the master key cannot be read,
/// [`ServeFailure::AuditUnavailable`] when the changes of the issuers cannot be recorded
/// (AUD-1.2), and [`ServeFailure`] when the log or its forwarding cannot start.
async fn forwarded_audit(
    inputs: &DataInputs<'_>,
) -> Result<Arc<AuditLog<&'static Place, SystemClock>>, ServeFailure> {
    let sealing = audit_sealing(inputs.secrets, inputs.startup)?;
    let durable = inputs.places.durable();
    let audit = started_audit_with(durable, inputs.startup.audit_group_commit, sealing).await?;
    let (clock, wait) = (SystemClock::new(), SystemWait::new());
    let time = ClaimTime {
        clock: &clock,
        wait: &wait,
    };
    record_issuer_changes(durable, audit.as_ref(), &inputs.issuers, time)
        .await
        .map_err(|_| ServeFailure::AuditUnavailable)?;
    let settings = inputs.startup.audit_forward.as_ref();
    super::forward::start_forwarding(settings, inputs.secrets, &audit)?;
    Ok(audit)
}

/// The audit log over the durable place `durable`, with the default group commit, sealing with
/// `sealing`, once its start-up record is confirmed (AUD-1.2).
///
/// # Errors
///
/// [`ServeFailure::AuditUnavailable`] when the log cannot start.
#[cfg(test)]
pub(super) async fn started_audit(
    durable: &'static Place,
    sealing: Sealing,
) -> Result<Arc<AuditLog<&'static Place, SystemClock>>, ServeFailure> {
    started_audit_with(durable, GroupCommit::default(), sealing).await
}

/// The audit log over the durable place `durable`, writing in groups as `settings` states
/// (AUD-6.3, AUD-6.6) and sealing with `sealing` (AUD-5), once its start-up record is confirmed
/// (AUD-1.2).
///
/// # Errors
///
/// [`ServeFailure::AuditUnavailable`] when the log cannot start.
async fn started_audit_with(
    durable: &'static Place,
    settings: GroupCommit,
    sealing: Sealing,
) -> Result<Arc<AuditLog<&'static Place, SystemClock>>, ServeFailure> {
    let audit = AuditLog::with_group_commit(
        durable,
        SystemClock::new(),
        SystemWait::new(),
        sealing,
        settings,
    )
    .map(Arc::new)
    .map_err(|_| ServeFailure::AuditUnavailable)?;
    audit
        .start()
        .await
        .map_err(|_| ServeFailure::AuditUnavailable)?;
    Ok(audit)
}

/// The dependencies whose availability `/readyz` reports (API-9.2): the audit log, the receipt
/// key, the durable place and the worker processes, if any.
pub(super) fn readiness(
    audit: Arc<dyn ReadinessProbe>,
    durable: &'static Place,
    workers: Option<Arc<WorkerPool>>,
) -> Vec<Arc<dyn ReadinessProbe>> {
    let mut readiness: Vec<Arc<dyn ReadinessProbe>> = vec![
        audit,
        Arc::new(SigningKeyHeld),
        Arc::new(StoreReadiness::new(durable)),
    ];
    readiness.extend(workers.map(|pool| pool as Arc<dyn ReadinessProbe>));
    readiness
}

/// The receipt signing key as a dependency of `/readyz` (API-9.2): it is read once at start-up,
/// which fails without it, and held in memory until the program stops, so it stays available.
struct SigningKeyHeld;

impl ReadinessProbe for SigningKeyHeld {
    fn is_available(&self) -> PortFuture<'_, bool> {
        Box::pin(async { true })
    }
}

/// The receipt component, with the receipt signing key read from the secrets directory. It states
/// the publication each request pinned, and still publishes the receipt keys without an adopted
/// publication (RCP-4.3). The keys read so far are returned with it, so that the keys read
/// later are compared with it (OPS-4.3a).
///
/// # Errors
///
/// [`ServeFailure`] when the key cannot be read.
pub(super) fn receipts(
    inputs: &DataInputs<'_>,
) -> Result<(Arc<dyn ReceiptIssuer>, ReadKeys), ServeFailure> {
    let mut keys = ReadKeys::default();
    let signing_key = inputs
        .secrets
        .signing_key(&inputs.startup.receipt_key)
        .map_err(|error| failure(&error))?;
    keys.signing(RECEIPT_SIGNING_KEY, signing_key.public_key())?;
    let key =
        ReceiptKey::from_pkcs8(signing_key.pkcs8()).map_err(|_| ServeFailure::SecretInvalid)?;
    drop(signing_key);
    let signer = ReceiptSigner::new(key, inputs.places.durable(), SystemClock::new());
    Ok((Arc::new(ReceiptComponent::new(signer)), keys))
}

/// The model registry over the durable place of `inputs`, with the second approver its
/// configuration declares (ADM-3).
fn model_registry(
    inputs: &DataInputs<'_>,
    clock: &Arc<dyn Clock>,
) -> Arc<DurableModelRegistry<&'static Place>> {
    Arc::new(DurableModelRegistry::new(
        inputs.places.durable(),
        Arc::clone(clock),
        second_approver(inputs.startup),
    ))
}

/// Whether a model needs a second approver, as the configuration declares it (ADM-3).
pub(super) const fn second_approver(startup: &StartupSettings) -> SecondApprover {
    if startup.require_second_approver {
        SecondApprover::Required
    } else {
        SecondApprover::NotRequired
    }
}

/// The executor of the worker processes, if any, and their pool once it started, which `/readyz`
/// asks (API-9.2).
pub(super) type Executors = (Option<Arc<PoolExecutor>>, Option<Arc<WorkerPool>>);

/// The executor of the worker processes and its pool. With a publication adopted at start-up,
/// its processes start now, prepared for that publication, and `/readyz` asks them (API-9.2);
/// without one, they start at the first execution, so that a publication adopted later is served
/// (EXD-4.8, API-9.2a). Each request reads the adopted publication it pinned, whichever it is
/// (LIM-5.5). With the engine in the main process, which no executor of 0.3.0 offers, there is
/// none: data requests then answer `ACC_REC_NO_EXECUTOR`.
pub(super) fn executors(
    inputs: &DataInputs<'_>,
    clock: &Arc<dyn Clock>,
) -> Result<Executors, ServeFailure> {
    if inputs.executor.mode() != ExecutorMode::Workers {
        return Ok((None, None));
    }
    let sources = inputs.startup.sources.clone();
    let Some(offered) = inputs.publications.offered() else {
        let declaration = pool_declaration(inputs, BTreeSet::new());
        let directories = Arc::new(PlatformDirectoryCheck);
        let executor = PoolExecutor::deferred(
            declaration,
            directories,
            Arc::clone(clock),
            sources,
            Arc::new(NoTableKeys),
        );
        return Ok((Some(Arc::new(executor)), None));
    };
    let locations = Publication::from_manifest(offered.manifest_id.as_str(), &offered.manifest())
        .readable_locations();
    let declaration = pool_declaration(inputs, locations);
    let pool = WorkerPool::start(declaration, &PlatformDirectoryCheck, Arc::clone(clock))
        .map(Arc::new)
        .map_err(|_| ServeFailure::WorkersUnavailable)?;
    let executor = PoolExecutor::new(Arc::clone(&pool), sources, Arc::new(NoTableKeys));
    Ok((Some(Arc::new(executor)), Some(pool)))
}

/// The declaration of the worker processes of the lane, prepared for `locations` (EXD-3.1,
/// EXD-3.2).
fn pool_declaration(inputs: &DataInputs<'_>, locations: BTreeSet<String>) -> PoolDeclaration {
    PoolDeclaration {
        program: inputs.worker.clone(),
        workers: inputs.startup.workers,
        resources: lane_resources(inputs),
        temporary_root: inputs.startup.storage.local_temporary.path.clone(),
        source_locations: locations.into_iter().collect(),
        recycling: inputs.executor.recycling(),
        cancel_grace: inputs.executor.cancel_grace(),
    }
}

/// The resources of one worker process of the lane (EXD-3.1).
fn lane_resources(inputs: &DataInputs<'_>) -> LaneResources {
    LaneResources::new(
        inputs.limits.worker_memory.bytes(),
        inputs.startup.worker_threads,
        inputs.limits.worker_temp.bytes(),
    )
}

/// The list of time zones, read once now from a worker process with the resources and the
/// timeout of the lane, and again at each opening while no read has succeeded (SES-3.3).
pub(super) async fn time_zones(
    inputs: &DataInputs<'_>,
    clock: &Arc<dyn Clock>,
) -> Arc<dyn TimeZoneNames> {
    let reading = TimeZoneReading {
        program: inputs.worker.clone(),
        resources: lane_resources(inputs),
        temporary_root: inputs.startup.storage.local_temporary.path.clone(),
        timeout: inputs.limits.timeout,
    };
    let clock = Arc::clone(clock);
    let read = move || {
        read_time_zone_names(&reading, &PlatformDirectoryCheck, &clock)
            .map_err(|_| TimeZonesUnavailable)
    };
    Arc::new(ReadOnceTimeZones::start(Arc::new(read)).await)
}

/// No key of an encrypted table: 0.3.0 declares none, so an encrypted table is a source that
/// cannot be read (EXD-4.13).
#[derive(Debug)]
struct NoTableKeys;

impl SourceKeys for NoTableKeys {
    fn encryption_key(&self, _physical: &str) -> Option<SecretText> {
        None
    }
}
