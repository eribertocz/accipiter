//! The real components of the data request path, wired into the core (ENG-2.2): the limits,
//! the model registry, the adopted publication, the compiler, the `DuckDB` worker processes,
//! the receipt component, the audit log, the kept receipts and the statuses of the requests, all
//! over the declared places (OPS-1.1, OPS-2, API-4.2, API-6). The audit log and the model
//! registry come first, so that the first adoption validates the active model and records its
//! failure (SES-6.2, SES-6.4); the executors and the receipts are built over the publication it
//! adopted. The list of time zones is read from a worker process before the worker processes
//! of the lane start, whether or not a publication was adopted (SES-3.3).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use accipiter_audit::AuditLog;
use accipiter_contracts::NonEmptyText;
use accipiter_core::interfaces::{
    ActiveModels, AuditTrail, CurrentPublication, Executor, PortFuture, PublicationState,
    ReadinessProbe, ReceiptIssuer,
};
use accipiter_core::{Clock, DataComponents, SystemClock, SystemRandomness};
use accipiter_executor_duckdb::{
    DucklakeCatalog, ExecutorMode, ExecutorSettings, LaneResources, PinKind, PoolDeclaration,
    PoolExecutor, Publication, PublishedTable, SecretText, SourceKeys, TimeZoneReading, WorkerPool,
    read_time_zone_names,
};
use accipiter_limits::{LaneLimits, Limits};
use accipiter_ports::{ModelVersions, TimeZoneNames, TimeZonesUnavailable};
use accipiter_receipt::{ReceiptComponent, ReceiptKey, ReceiptSigner};
use accipiter_semantic::{DurableModelRegistry, SecondApprover, SemanticCompiler};
use accipiter_session::{AdoptionList, Publications};
use accipiter_storage::places::{Place, Places};
use accipiter_storage::receipts::DurableReceipts;
use accipiter_storage::requests::DurableRequestStatuses;
use accipiter_storage::secrets::SecretsDirectory;
use accipiter_storage::{PlatformDirectoryCheck, StoreReadiness};

use super::ServeFailure;
use super::publication::{Adopter, AdoptionServices, AdoptionSource, Catalog};
use super::secrets::failure;
use super::sessions::{SessionInputs, SessionSources, session_service};
use super::time_zones::ReadOnceTimeZones;
use crate::configuration::StartupSettings;

/// The name of the worker binary, next to the main one (OPS-1.1).
const WORKER: &str = "accipiter-worker";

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
    pub secrets: &'a SecretsDirectory,
    /// The publication offered, shared with the request path (SES-6.2, SES-6.5).
    pub publications: Arc<Publications>,
    /// Where publications are adopted from, at start-up and then periodically (SES-6.1); `None`
    /// keeps the publication of `publications` as it is.
    pub adoption: Option<AdoptionSource>,
    /// The `accipiter-worker` binary (OPS-1.1).
    pub worker: PathBuf,
    /// What the session component is built from (SES-2.9, SES-3).
    pub sessions: SessionInputs,
}

/// The `accipiter-worker` binary in the directory of the running `accipiter` (OPS-1.1).
///
/// # Errors
///
/// [`ServeFailure::WorkerMissing`] when it is not there.
pub fn worker_program(main: &Path) -> Result<PathBuf, ServeFailure> {
    let name = format!("{WORKER}{}", std::env::consts::EXE_SUFFIX);
    let worker = main.parent().ok_or(ServeFailure::WorkerMissing)?.join(name);
    if worker.is_file() {
        Ok(worker)
    } else {
        Err(ServeFailure::WorkerMissing)
    }
}

/// The components of the data request path over `inputs`.
///
/// # Errors
///
/// [`ServeFailure`] when the receipt key cannot be read, the audit log cannot start or the
/// worker processes cannot start.
pub async fn data_components(mut inputs: DataInputs<'_>) -> Result<DataComponents, ServeFailure> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let durable = inputs.places.durable();
    let audit = started_audit(durable).await?;
    let registry = Arc::new(DurableModelRegistry::new(
        durable,
        Arc::clone(&clock),
        second_approver(inputs.startup),
    ));
    let services = AdoptionServices {
        models: Arc::clone(&registry) as Arc<dyn ActiveModels>,
        audit: Arc::clone(&audit) as Arc<dyn AuditTrail>,
        clock: Arc::clone(&clock),
    };
    let adoption = inputs.adoption.take();
    let catalog = adopt(durable, adoption, &inputs.publications, services).await;
    let receipts = receipts(&inputs)?;
    let time_zones = time_zones(&inputs, &clock).await;
    let (executors, workers) = executors(&inputs, &clock)?;
    let readiness = readiness(Arc::clone(&audit) as _, durable, workers);
    let sources = SessionSources {
        places: inputs.places,
        secrets: inputs.secrets,
        publications: Arc::clone(&inputs.publications),
        catalog,
        models: Arc::clone(&registry) as Arc<dyn ActiveModels>,
        versions: Arc::clone(&registry) as Arc<dyn ModelVersions>,
        time_zones,
        clock: Arc::clone(&clock),
    };
    let sessions = session_service(inputs.sessions, sources).await?;
    Ok(DataComponents {
        clock: Arc::clone(&clock),
        limits: Arc::new(Limits::new(inputs.limits, Arc::clone(&clock))),
        models: Arc::clone(&registry) as Arc<dyn ActiveModels>,
        registry,
        publication: Arc::clone(&inputs.publications) as Arc<dyn CurrentPublication>,
        compiler: Arc::new(SemanticCompiler),
        executors,
        receipts,
        audit,
        kept_receipts: Arc::new(DurableReceipts::new(durable)),
        statuses: Arc::new(DurableRequestStatuses::new(durable)),
        sessions,
        business_time_zone: inputs.startup.business_time_zone.clone(),
        readiness,
    })
}

/// The audit log over the durable place `durable`, once its start-up record is confirmed
/// (AUD-1.2).
///
/// # Errors
///
/// [`ServeFailure::AuditUnavailable`] when the log cannot start.
async fn started_audit(
    durable: &'static Place,
) -> Result<Arc<AuditLog<&'static Place, SystemClock>>, ServeFailure> {
    let audit = AuditLog::new(durable, SystemClock::new(), &SystemRandomness::new())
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
fn readiness(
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

/// Adopts the publication `source` names at start-up, then watches its pointer in the
/// background (SES-6.1, SES-6.2). The list of adoptions is kept in the durable place `durable`
/// (SES-6.6). The catalog is kept for as long as the program serves, and returned, so that the
/// sessions read the adopted publications from it too (SES-4.1); without a source, it is a
/// catalog that cannot be reached, and nothing is adopted.
async fn adopt(
    durable: &'static Place,
    source: Option<AdoptionSource>,
    publications: &Arc<Publications>,
    services: AdoptionServices,
) -> &'static Catalog {
    let Some(source) = source else {
        return Box::leak(Box::new(Catalog::Unreachable));
    };
    let catalog: &'static Catalog = Box::leak(Box::new(source.catalog));
    let list = AdoptionList::new(durable, catalog, source.environment);
    let adopter = Arc::new(Adopter::new(
        list,
        Arc::clone(publications),
        source.interval,
        services,
    ));
    adopter.read().await;
    adopter.watch();
    catalog
}

/// The receipt signing key as a dependency of `/readyz` (API-9.2): it is read once at start-up,
/// which fails without it, and held in memory until the program stops, so it stays available.
struct SigningKeyHeld;

impl ReadinessProbe for SigningKeyHeld {
    fn is_available(&self) -> PortFuture<'_, bool> {
        Box::pin(async { true })
    }
}

/// The receipt component, with the receipt signing key read from the secrets directory; without
/// an adopted publication, receipts that no data request reaches, and still the receipt keys
/// (RCP-4.3).
///
/// # Errors
///
/// [`ServeFailure`] when the key cannot be read or the publication cannot be stated.
fn receipts(inputs: &DataInputs<'_>) -> Result<Arc<dyn ReceiptIssuer>, ServeFailure> {
    let signing_key = inputs
        .secrets
        .signing_key(&inputs.startup.receipt_key)
        .map_err(|error| failure(&error))?;
    let key =
        ReceiptKey::from_pkcs8(signing_key.pkcs8()).map_err(|_| ServeFailure::SecretInvalid)?;
    drop(signing_key);
    let signer = ReceiptSigner::new(key, inputs.places.durable(), SystemClock::new());
    Ok(match inputs.publications.offered() {
        Some(offered) => {
            let publication = accipiter_receipt::Publication {
                manifest_id: NonEmptyText::try_from(offered.manifest_id.as_str().to_owned())
                    .map_err(|_| ServeFailure::PublicationUnreadable)?,
                published_at: offered.published_at.clone(),
            };
            Arc::new(ReceiptComponent::new(signer, publication))
        }
        None => Arc::new(ReceiptComponent::without_publication(signer)),
    })
}

/// Whether a model needs a second approver, as the configuration declares it (ADM-3).
const fn second_approver(startup: &StartupSettings) -> SecondApprover {
    if startup.require_second_approver {
        SecondApprover::Required
    } else {
        SecondApprover::NotRequired
    }
}

/// The executors and the pool of their worker processes, which `/readyz` asks (API-9.2).
type Executors = (Vec<Arc<dyn Executor>>, Option<Arc<WorkerPool>>);

/// The executor of the worker processes, over the adopted publication, and its pool. Without a
/// publication, or with the engine in the main process, which no executor of 0.3.0 offers,
/// there is none: data requests then answer `ACC_REC_NO_DATA_PUBLICATION` or
/// `ACC_REC_NO_EXECUTOR`, and readiness asks no worker (API-9.2a).
fn executors(inputs: &DataInputs<'_>, clock: &Arc<dyn Clock>) -> Result<Executors, ServeFailure> {
    let (Some(offered), PublicationState::Adopted(_)) =
        (inputs.publications.offered(), inputs.publications.state())
    else {
        return Ok((Vec::new(), None));
    };
    if inputs.executor.mode() != ExecutorMode::Workers {
        return Ok((Vec::new(), None));
    }
    let publication = Publication {
        id: offered.manifest_id.as_str().to_owned(),
        readable_until: offered.readable_until,
        tables: offered.tables.iter().map(published_table).collect(),
    };
    let locations: BTreeSet<String> = publication
        .tables
        .iter()
        .flat_map(PublishedTable::read_paths)
        .map(readable_location)
        .collect();
    let declaration = PoolDeclaration {
        program: inputs.worker.clone(),
        workers: inputs.startup.workers,
        resources: lane_resources(inputs),
        temporary_root: inputs.startup.storage.local_temporary.path.clone(),
        source_locations: locations.into_iter().collect(),
        recycling: inputs.executor.recycling(),
        cancel_grace: inputs.executor.cancel_grace(),
    };
    let pool = WorkerPool::start(declaration, &PlatformDirectoryCheck, Arc::clone(clock))
        .map(Arc::new)
        .map_err(|_| ServeFailure::WorkersUnavailable)?;
    let executor = PoolExecutor::new(
        Arc::clone(&pool),
        publication,
        inputs.startup.sources.clone(),
        Arc::new(NoTableKeys),
    );
    Ok((vec![Arc::new(executor)], Some(pool)))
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
async fn time_zones(inputs: &DataInputs<'_>, clock: &Arc<dyn Clock>) -> Arc<dyn TimeZoneNames> {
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

/// What a worker process may read for a path a table is read from (EXD-3.2): a remote prefix as
/// it is; a local path, which names the file of a `DuckDB` table or the metadata file of a
/// `DuckLake` catalog, through the directory that holds it.
fn readable_location(location: &str) -> String {
    if location.contains("://") {
        return location.to_owned();
    }
    Path::new(location).parent().map_or_else(
        || location.to_owned(),
        |parent| parent.to_string_lossy().into_owned(),
    )
}

/// A table of the manifest as the executor reads it, with the catalog of its location. The
/// pinned Mergus schema has no `data_path`, so the catalog has none and the data path of its
/// metadata applies (EXD-4.5).
pub fn published_table(table: &accipiter_session::ManifestTable) -> PublishedTable {
    use accipiter_session::PinKind as Stated;
    PublishedTable {
        physical: table.physical.clone(),
        engine: table.engine.clone(),
        location: table.location.clone(),
        encrypted: table.encrypted,
        pin: match table.pin {
            Stated::DucklakeSnapshot => PinKind::DucklakeSnapshot,
            Stated::IcebergSnapshot => PinKind::IcebergSnapshot,
            Stated::DeltaVersion => PinKind::DeltaVersion,
            Stated::ParquetFiles => PinKind::ParquetFiles,
            Stated::Connect => PinKind::Connect,
            Stated::OtherEngineTable => PinKind::OtherEngineTable,
            Stated::Live => PinKind::Live,
        },
        snapshot_id: table.snapshot_id.clone(),
        data_token: table.data_token.clone(),
        catalog: table.catalog.as_ref().map(|catalog| DucklakeCatalog {
            engine: catalog.engine.clone(),
            location: catalog.location.clone(),
            snapshot_id: catalog.snapshot_id.clone(),
            data_path: None,
        }),
    }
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
