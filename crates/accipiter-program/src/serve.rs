//! `accipiter serve`: the observability, the adoption of the publications, the real components,
//! the API door, and the wait for the stop signal (ADM-2.12, API-1.4, API-2.2, IDN-9, IDN-12.4,
//! OPS-1, OPS-5, SES-6.1, SES-6.2).
//!
//! The start-up runs in this order: the worker binary next to the main one (OPS-1.1), the
//! Mergus catalog, then [`start_serving`]: the warning of development mode, in direct mode the
//! certificate chain and the private key of the door (API-2.2, OPS-4.1a), the places and their
//! probe of conditional writes (OPS-2.1, OPS-2.3), the clock check against the issuers
//! (OPS-1.4), the real components of the request path wired into the core (ENG-2.2), among them
//! the first adoption of the publication and the periodic read of the pointer (SES-6.1,
//! SES-6.2) and the read of the list of time zones from a worker process (SES-3.3), the sealer
//! of the audit log (AUD-7.1), and the door. On the stop signal the door stops, then the audit
//! log writes the final record of its chain and the last seal (AUD-6.4).

mod clock;
pub mod data;
pub mod keys;
pub mod publication;
mod secrets;
pub mod sessions;
mod time_zones;
mod tls;

use std::future::{Future, poll_fn};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;

use accipiter_contracts::codes::StartupCode;
use accipiter_core::{
    Components, DevelopmentTokenIssuer, QueryPath, RequestPath, SystemClock, SystemRandomness,
    TokenValidator,
};
use accipiter_door_api::{ApiDoor, DoorError, DoorSwitch, start};
use accipiter_identity::{
    DevelopmentIssuer, DevelopmentMode, FetchedKeySource, HyperTransport, IdentitySettings,
    Introspector, JwtValidator,
};

use accipiter_session::Publications;
use accipiter_storage::places::{Places, StorageCode, StorageError, probe_conditional_writes};
use accipiter_storage::secrets::SecretsDirectory;

use crate::Outcome;
use crate::configuration::{Configuration, load, reference_schema};
use crate::events::StandardErrorSink;
use crate::telemetry::{EXCHANGE_TIME, ExportFailure, OtlpEndpoint, Telemetry};

/// The warning written to standard error at every start in development mode (IDN-12.4).
const DEVELOPMENT_WARNING: &str = "WARNING: development mode: the test issuer accepts tokens from POST /dev/token; never use it in production\n";

/// Why `serve` stopped before it served. Each line is fixed: no address, no system message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServeFailure {
    /// The door cannot listen on its address (API-2.2).
    Listen,
    /// The certificate chain of the door in direct mode cannot be read, holds no PEM
    /// certificate, or does not match the private key (API-2.2).
    TlsCertificate,
    /// The certificate authorities of the platform cannot be read, so issuer keys cannot be
    /// fetched (IDN-2.4).
    CertificateAuthorities,
    /// The randomness failed while generating the keys of the test issuer (IDN-12.5).
    Randomness,
    /// The runtime cannot be created.
    Runtime,
    /// The stop signal cannot be awaited: its handler cannot be installed.
    Signal,
    /// The door stopped serving by itself.
    DoorStopped,
    /// The exporters of the telemetry cannot be built (OPS-5.1).
    Telemetry,
    /// The secrets directory may be read by another user (OPS-4.1).
    SecretsPermissions,
    /// A secret does not have the form its use requires: a client secret of introspection that
    /// is not a password (IDN-9.5), or a TLS private key that is not one PEM private key
    /// (API-2.2), among others (OPS-4.1a).
    SecretInvalid,
    /// Two uses share the same key: the configuration keys `first` and `second` (OPS-4.3a).
    KeyReused {
        /// The configuration key read first.
        first: &'static str,
        /// The configuration key read second.
        second: &'static str,
    },
    /// The `accipiter-worker` binary is not next to the main one (OPS-1.1).
    WorkerMissing,
    /// The worker processes cannot start (EXD-1.3).
    WorkersUnavailable,
    /// The audit log cannot start (AUD-1.1).
    AuditUnavailable,
    /// The adopted publication cannot be stated in a receipt (RCP-2.3).
    PublicationUnreadable,
    /// A place cannot be opened, or does not honor conditional writes (OPS-2.1, OPS-2.3).
    Storage(StorageCode),
}

impl ServeFailure {
    /// The line `serve` prints on standard output.
    pub fn line(self) -> String {
        match self {
            Self::Storage(code) => format!("{}: {}\n", code.text(), code.message()),
            Self::KeyReused { first, second } => {
                let code = StartupCode::OpsKeyReused;
                format!("{}: {} ({first}, {second})\n", code.text(), code.message())
            }
            other => other.fixed_line().to_owned(),
        }
    }

    /// The fixed line of a failure that is not of a place.
    const fn fixed_line(self) -> &'static str {
        match self {
            Self::Listen => "ACC_INTERNAL: cannot listen on doors.api.listen\n",
            Self::TlsCertificate => {
                "ACC_INTERNAL: cannot use the TLS certificate of doors.api.tls\n"
            }
            Self::CertificateAuthorities => {
                "ACC_INTERNAL: cannot read the certificate authorities\n"
            }
            Self::Randomness => "ACC_INTERNAL: the randomness failed\n",
            Self::Runtime => "ACC_INTERNAL: cannot start the runtime\n",
            Self::Signal => "ACC_INTERNAL: cannot wait for the stop signal\n",
            Self::DoorStopped => "ACC_INTERNAL: the door stopped\n",
            Self::Telemetry => "ACC_INTERNAL: cannot start the telemetry export\n",
            Self::SecretsPermissions => {
                "ACC_OPS_SECRETS_PERMISSIONS: The secrets store has unsafe permissions.\n"
            }
            Self::SecretInvalid => {
                "ACC_OPS_SECRET_INVALID: A secret does not have the form its use requires.\n"
            }
            Self::WorkerMissing => "ACC_INTERNAL: the accipiter-worker binary is missing\n",
            Self::WorkersUnavailable => "ACC_INTERNAL: cannot start the worker processes\n",
            Self::AuditUnavailable => {
                "ACC_AUD_UNAVAILABLE: The audit log is unavailable. Try again later.\n"
            }
            Self::PublicationUnreadable => "ACC_INTERNAL: cannot read the adopted publication\n",
            Self::Storage(_) | Self::KeyReused { .. } => "",
        }
    }
}

impl From<StorageError> for ServeFailure {
    fn from(error: StorageError) -> Self {
        Self::Storage(error.code())
    }
}

/// Runs `accipiter serve` with the configuration `files` until SIGINT (Ctrl-C on Windows).
///
/// An invalid configuration prints its report and exits 1, with nothing listening (ADM-2.11).
/// Once listening, nothing is written on standard output (API-2.2). Everything the components
/// emit goes through the telemetry of the program (OPS-5.1); what is queued is exported when
/// `serve` stops.
pub fn run(files: &[PathBuf]) -> Outcome {
    let configuration = match load(files, &reference_schema().schema) {
        Ok(configuration) => configuration,
        Err(report) => return Outcome::new(report.text(), 1),
    };
    let served = telemetry(configuration.telemetry.as_ref()).and_then(|telemetry| {
        let served = tracing::dispatcher::with_default(telemetry.dispatch(), || {
            serve_until_signal(configuration)
        });
        telemetry.shutdown();
        served
    });
    match served {
        Ok(()) => Outcome::new(String::new(), 0),
        Err(failure) => Outcome::new(failure.line(), 1),
    }
}

/// The telemetry of `serve`: the system clock and randomness, the restricted technical log on
/// standard error, and the export to `endpoint`, if any (OPS-5.1, OPS-5.3).
fn telemetry(endpoint: Option<&OtlpEndpoint>) -> Result<Telemetry, ServeFailure> {
    Telemetry::start(
        endpoint,
        EXCHANGE_TIME,
        Arc::new(SystemClock::new()),
        Arc::new(SystemRandomness::new()),
        Box::new(std::io::stderr()),
    )
    .map_err(|failure| match failure {
        ExportFailure::CertificateAuthorities => ServeFailure::CertificateAuthorities,
        ExportFailure::Exporter => ServeFailure::Telemetry,
    })
}

/// Serves on a runtime of its own until SIGINT (Ctrl-C on Windows). The worker binary is
/// checked first (OPS-1.1); the first publication is adopted before the door starts, and the
/// pointer is read again every `sessions.publication_poll_seconds` (SES-6.1, SES-6.2). Once the
/// door is closed, the audit log writes its final record and the last seal (AUD-6.4); if it
/// cannot, the chain has no final record, as after a stop that is not orderly.
fn serve_until_signal(configuration: Configuration) -> Result<(), ServeFailure> {
    let main = std::env::current_exe().map_err(|_| ServeFailure::WorkerMissing)?;
    let worker = data::worker_program(&main)?;
    let dispatch = tracing::dispatcher::get_default(Clone::clone);
    runtime(&dispatch).and_then(|runtime| {
        runtime.block_on(async {
            let catalog = publication::open_catalog(
                &configuration.mergus,
                configuration.secrets_directory.as_deref(),
                Arc::new(SystemClock::new()),
            )?;
            let adoption = publication::AdoptionSource {
                catalog,
                environment: configuration.mergus.environment.clone(),
                interval: configuration.mergus.poll_interval,
            };
            let publications = Arc::new(Publications::new());
            let (door, sealer) =
                start_serving(configuration, publications, Some(adoption), worker).await?;
            let stopped = until_stopped(door, async {
                tokio::signal::ctrl_c()
                    .await
                    .map_err(|_| ServeFailure::Signal)
            })
            .await;
            let _ = sealer.shutdown().await;
            stopped
        })
    })
}

/// The runtime of `serve`: several threads, so that a request that waits for an issuer holds
/// no other request, and the health checks never wait for an issuer (IDN-4.6). The identity
/// component waits for each exchange off the asynchronous threads. Every thread of the runtime
/// has `dispatch` as its subscriber, as the thread that starts it does (OPS-5.1).
///
/// # Errors
///
/// [`ServeFailure::Runtime`] when the runtime cannot be created.
fn runtime(dispatch: &tracing::Dispatch) -> Result<tokio::runtime::Runtime, ServeFailure> {
    let dispatch = dispatch.clone();
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .on_thread_start(move || {
            // The default must last as long as the thread, which outlives this closure: the
            // guard is not dropped, and the default ends with the thread.
            std::mem::forget(tracing::dispatcher::set_default(&dispatch));
        })
        .build()
        .map_err(|_| ServeFailure::Runtime)
}

/// A replica that serves: its door, `None` when it is turned off (API-1.4), and the sealer of
/// its audit log, which closes the log on an orderly shutdown (AUD-6.4).
pub type Serving = (Option<ApiDoor>, Arc<data::ReplicaSealer>);

/// Builds the real components over the places and the publication offered `publications`,
/// adopting from `adoption` when there is one (SES-6.2), with the worker binary `worker`, and
/// starts the door, which it returns with the sealer of the audit log. In development mode it
/// first writes the warning of IDN-12.4 on standard error. The places are kept for as long as
/// the program runs (OPS-1.2: nothing irreplaceable is on the replica).
///
/// # Errors
///
/// [`ServeFailure`] when a place cannot be opened, a component cannot be built or the door
/// cannot listen.
pub async fn start_serving(
    configuration: Configuration,
    publications: Arc<Publications>,
    adoption: Option<publication::AdoptionSource>,
    worker: PathBuf,
) -> Result<Serving, ServeFailure> {
    let Configuration {
        identity,
        door,
        secrets_directory,
        limits,
        executor,
        startup,
        sessions,
        mergus,
        ..
    } = configuration;
    if identity.development_mode() == DevelopmentMode::Enabled {
        eprint!("{DEVELOPMENT_WARNING}");
    }
    let directory = secrets_directory
        .as_deref()
        .ok_or(ServeFailure::SecretInvalid)?;
    let secrets = SecretsDirectory::open(directory).map_err(|error| secrets::failure(&error))?;
    let door = tls::door_switch(door, &secrets)?;
    let places = Places::open(&startup.storage, &secrets, Arc::new(SystemClock::new())).await?;
    probe_conditional_writes(
        places.durable(),
        &SystemClock::new(),
        &SystemRandomness::new(),
    )
    .await?;
    let places: &'static Places = Box::leak(Box::new(places));
    clock::check(&identity).await;
    let sessions = sessions::SessionInputs {
        configuration: sessions,
        resource: identity.resource().to_owned(),
        environment: mergus.environment,
        business_time_zone: startup.business_time_zone.clone(),
    };
    let first_stages = Arc::new(RequestPath::new(components(identity, Some(directory))?));
    let inputs = data::DataInputs {
        startup: &startup,
        limits,
        executor,
        places,
        secrets: &secrets,
        publications,
        adoption,
        worker,
        sessions,
    };
    start_door(door, first_stages, inputs).await
}

/// The door of `door` over the request path of `first_stages` and of the data components of
/// `inputs`, with the sealer of the audit log.
async fn start_door(
    door: DoorSwitch,
    first_stages: Arc<RequestPath>,
    inputs: data::DataInputs<'_>,
) -> Result<Serving, ServeFailure> {
    let (components, sealer) = data::data_components(inputs).await?;
    let path = Arc::new(QueryPath::new(first_stages, components));
    let door = start(door, path).await.map_err(|error| match error {
        DoorError::Tls(error) => tls::failure(error),
        DoorError::Listen(_) => ServeFailure::Listen,
    })?;
    Ok((door, sealer))
}

/// The system clock, the real randomness, the key source and the introspection with their
/// HTTPS client, the JWT validator, the test issuer in development mode, and the standard-error
/// sink. The client secrets of introspection are read from `secrets_directory` (IDN-9.5).
fn components(
    identity: IdentitySettings,
    secrets_directory: Option<&Path>,
) -> Result<Components, ServeFailure> {
    let randomness = Arc::new(SystemRandomness::new());
    let mode = identity.development_mode();
    let secrets = secrets::introspection_secrets(&identity, secrets_directory)?;
    let transport = HyperTransport::new(mode).map_err(|_| ServeFailure::CertificateAuthorities)?;
    let introspector = Introspector::new(
        &identity,
        &secrets,
        transport.clone(),
        SystemClock::new(),
        mode,
    );
    let keys = FetchedKeySource::new(&identity, transport, SystemClock::new(), mode);
    let development = DevelopmentIssuer::generate(&identity, randomness.as_ref())
        .map_err(|_| ServeFailure::Randomness)?;
    let (validator, development): (
        Arc<dyn TokenValidator>,
        Option<Arc<dyn DevelopmentTokenIssuer>>,
    ) = if let Some(issuer) = development {
        let validator =
            JwtValidator::new(identity, issuer.key_source(keys)).with_introspection(introspector);
        (Arc::new(validator), Some(Arc::new(issuer)))
    } else {
        let validator = JwtValidator::new(identity, keys).with_introspection(introspector);
        (Arc::new(validator), None)
    };
    Ok(Components {
        clock: Arc::new(SystemClock::new()),
        randomness,
        validator,
        events: Arc::new(StandardErrorSink),
        development,
    })
}

/// Serves `door`, if it listens, until `shutdown` completes; then the listener is closed.
/// Turned off, nothing listens and only `shutdown` is awaited (API-1.4).
///
/// # Errors
///
/// The error of `shutdown` when the stop signal cannot be awaited, and
/// [`ServeFailure::DoorStopped`] when the door stops serving by itself (API-2.2).
pub async fn until_stopped(
    door: Option<ApiDoor>,
    shutdown: impl Future<Output = Result<(), ServeFailure>>,
) -> Result<(), ServeFailure> {
    let mut shutdown = pin!(shutdown);
    let Some(door) = door else {
        return shutdown.await;
    };
    let mut serving = pin!(door.serve());
    poll_fn(|context| {
        if let Poll::Ready(stopped) = shutdown.as_mut().poll(context) {
            return Poll::Ready(stopped);
        }
        match serving.as_mut().poll(context) {
            Poll::Ready(()) => Poll::Ready(Err(ServeFailure::DoorStopped)),
            Poll::Pending => Poll::Pending,
        }
    })
    .await
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod consistency_tests;
