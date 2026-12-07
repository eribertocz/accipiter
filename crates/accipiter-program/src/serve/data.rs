//! The real components of the data request path, wired into the core (ENG-2.2): the limits,
//! the model registry, the adopted publication, the compiler, the `DuckDB` worker processes,
//! the receipt component, the audit log, the kept receipts and the statuses of the requests, all
//! over the declared places (OPS-1.1, OPS-2, API-4.2, API-6).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use accipiter_audit::AuditLog;
use accipiter_contracts::{NonEmptyText, SignedReceipt};
use accipiter_core::interfaces::{
    ActiveModels, Executor, FingerprintFailure, PortFuture, PublicationState, ReadinessProbe,
    ReceiptFacts, ReceiptFailure, ReceiptIssuer, ResultColumn, ResultFingerprinter,
};
use accipiter_core::{Clock, DataComponents, SystemClock, SystemRandomness};
use accipiter_executor_duckdb::{
    ExecutorMode, ExecutorSettings, LaneResources, PinKind, PoolDeclaration, PoolExecutor,
    Publication, PublishedTable, SecretText, SourceKeys, WorkerPool,
};
use accipiter_limits::{LaneLimits, Limits};
use accipiter_receipt::{ReceiptComponent, ReceiptKey, ReceiptSigner};
use accipiter_semantic::{DurableModelRegistry, SecondApprover, SemanticCompiler};
use accipiter_session::Publications;
use accipiter_storage::places::Places;
use accipiter_storage::receipts::DurableReceipts;
use accipiter_storage::requests::DurableRequestStatuses;
use accipiter_storage::secrets::SecretsDirectory;
use accipiter_storage::{PlatformDirectoryCheck, StoreReadiness};

use super::ServeFailure;
use super::secrets::failure;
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
    /// The adopted publication, if any (SES-6.2).
    pub publications: &'a Publications,
    /// The `accipiter-worker` binary (OPS-1.1).
    pub worker: PathBuf,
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
pub async fn data_components(inputs: DataInputs<'_>) -> Result<DataComponents, ServeFailure> {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let durable = inputs.places.durable();
    let approver = second_approver(inputs.startup);
    let audit = AuditLog::new(durable, SystemClock::new(), &SystemRandomness::new())
        .map(Arc::new)
        .map_err(|_| ServeFailure::AuditUnavailable)?;
    audit
        .start()
        .await
        .map_err(|_| ServeFailure::AuditUnavailable)?;
    let receipts = receipts(&inputs)?;
    let registry = Arc::new(DurableModelRegistry::new(
        durable,
        Arc::clone(&clock),
        approver,
    ));
    let (executors, workers) = executors(&inputs, &clock)?;
    let mut readiness: Vec<Arc<dyn ReadinessProbe>> = vec![
        Arc::clone(&audit) as Arc<dyn ReadinessProbe>,
        Arc::new(SigningKeyHeld),
        Arc::new(StoreReadiness::new(durable)),
    ];
    readiness.extend(workers.map(|pool| pool as Arc<dyn ReadinessProbe>));
    Ok(DataComponents {
        clock: Arc::clone(&clock),
        limits: Arc::new(Limits::new(inputs.limits, Arc::clone(&clock))),
        models: Arc::clone(&registry) as Arc<dyn ActiveModels>,
        registry,
        publication: Arc::new(inputs.publications.state().clone()),
        compiler: Arc::new(SemanticCompiler),
        executors,
        receipts,
        audit,
        kept_receipts: Arc::new(DurableReceipts::new(durable)),
        statuses: Arc::new(DurableRequestStatuses::new(durable)),
        business_time_zone: inputs.startup.business_time_zone.clone(),
        readiness,
    })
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
/// an adopted publication, receipts that no data request reaches.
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
    Ok(match inputs.publications.offered() {
        Some(offered) => {
            let publication = accipiter_receipt::Publication {
                manifest_id: NonEmptyText::try_from(offered.manifest_id.as_str().to_owned())
                    .map_err(|_| ServeFailure::PublicationUnreadable)?,
                published_at: offered.published_at.clone(),
            };
            let signer = ReceiptSigner::new(key, inputs.places.durable(), SystemClock::new());
            Arc::new(ReceiptComponent::new(signer, publication))
        }
        None => Arc::new(NoPublication),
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
        .map(|table| readable_location(&table.location))
        .collect();
    let declaration = PoolDeclaration {
        program: inputs.worker.clone(),
        workers: inputs.startup.workers,
        resources: LaneResources::new(
            inputs.limits.worker_memory.bytes(),
            inputs.startup.worker_threads,
            inputs.limits.worker_temp.bytes(),
        ),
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

/// What a worker process may read for a table at `location` (EXD-3.2): a remote prefix as it
/// is; a local path, which for a `DuckDB` table names its file, through the directory that
/// holds it.
fn readable_location(location: &str) -> String {
    if location.contains("://") {
        return location.to_owned();
    }
    Path::new(location).parent().map_or_else(
        || location.to_owned(),
        |parent| parent.to_string_lossy().into_owned(),
    )
}

/// A table of the manifest as the executor reads it.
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

/// The receipts while no publication is adopted. No data request reaches them: without a
/// publication, the request stops at stage 4 with `ACC_REC_NO_DATA_PUBLICATION` (REC-5.3).
struct NoPublication;

impl ReceiptIssuer for NoPublication {
    fn fingerprinter(
        &self,
        _columns: &[ResultColumn],
    ) -> Result<Box<dyn ResultFingerprinter>, FingerprintFailure> {
        Err(FingerprintFailure::Internal)
    }

    fn issue<'a>(
        &'a self,
        _facts: &'a ReceiptFacts,
    ) -> PortFuture<'a, Result<SignedReceipt, ReceiptFailure>> {
        Box::pin(async { Err(ReceiptFailure::Internal) })
    }
}
