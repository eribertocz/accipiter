//! `accipiter serve`: the observability, the adoption of the publications, the real components,
//! the doors, and the wait for the stop signal (ADM-2.12, API-1.4, API-2.2, IDN-9, IDN-12.4,
//! OPS-1, OPS-5, SES-6.1, SES-6.2).
//!
//! The start-up runs in this order: the worker binary (OPS-1.1), the Mergus catalog, then
//! [`start_serving`]: the warning of development mode, in direct mode the certificate chain and
//! the private key of the door (API-2.2, OPS-4.1a), the places ([`data::open_places`]: one
//! replica of local places, their locks, the probe of conditional writes and the protection of
//! the audit log, OPS-2.1, OPS-2.3, OPS-2.9, OPS-2.13), the clock check against the issuers,
//! whose HTTPS client reads the file of the operator's authorities (OPS-1.4, IDN-2.4a), the real
//! components of the request path (ENG-2.2), among them the first adoption of the publication
//! and the periodic read of the pointer (SES-6.1, SES-6.2), the forwarding of the audit log
//! (AUD-8.6), the record of the changes of the issuers (AUD-3.6), the read of the list of time zones from a worker process (SES-3.3) and the sealer
//! of the audit log (AUD-7.1), and the door. On a stop signal the replica stops in
//! order ([`stop`], ADM-10.3).

mod audit;
pub mod backup;
mod cache;
mod clock;
pub mod data;
pub mod discover;
mod door;
mod failure;
mod forward;
pub mod installation;
mod issuers;
mod jobs;
pub mod keys;
mod limits;
mod pool;
pub mod publication;
mod quota;
mod readings;
mod secrets;
pub mod sessions;
pub mod stop;
mod time_zones;
mod timestamps;
mod tls;
pub mod usage;
pub mod verify;
pub mod worker;

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Arc;

use accipiter_core::{
    Clock, Components, DevelopmentTokenIssuer, RequestPath, SystemClock, SystemRandomness,
    TokenValidator,
};
use accipiter_identity::{
    ComparedIssuers, DevelopmentIssuer, FetchedKeySource, HyperTransport, IdentitySettings,
    InstallationTransport, Introspector, JwtValidator,
};

use accipiter_ports::MonotonicInstant;
use accipiter_session::Publications;
use accipiter_storage::secrets::SecretReader;

use crate::Outcome;
use crate::configuration::{Configuration, load, reference_schema};
use crate::events::StandardErrorSink;
use crate::process_log::{LineLevel, ProcessLog, STARTED, STOPPED, STOPPING};
use crate::telemetry::{EXCHANGE_TIME, ExportFailure, OtlpEndpoint, Telemetry};
use clock::ReplicaClock;
pub use failure::ServeFailure;
use stop::{Serving, StopSignals};

/// The warning written to standard error at every start in development mode (IDN-12.4).
const DEVELOPMENT_WARNING: &str = "WARNING: development mode: the test issuer accepts tokens from POST /dev/token; never use it in production";

/// The warning written to standard error at every start with plain HTTP on one computer
/// (API-2.2a).
const ONE_COMPUTER_WARNING: &str =
    "plain HTTP on this computer only: no other computer can connect";

/// The warning of every start in an installation whose transport is `transport`, if it has one.
const fn transport_warning(transport: InstallationTransport) -> Option<&'static str> {
    match transport {
        InstallationTransport::Https => None,
        InstallationTransport::OneComputer => Some(ONE_COMPUTER_WARNING),
        InstallationTransport::Development => Some(DEVELOPMENT_WARNING),
    }
}

/// The start of the line that names the choices of the company that took their default
/// (ADM-10.12).
const DEFAULT_CHOICES: &str = "default values: ";

/// The start of the line that tells the memory of the replica when no budget compares it
/// (LIM-2.6).
const DECLARED_MEMORY: &str = "memory of the worker processes, the main process and the cache: ";

/// Runs `accipiter serve` with the configuration `files` until a stop signal (ADM-10.3).
///
/// Everything it writes is JSON lines (ADM-10.4): `started`, `stopping` and `stopped` on standard
/// output. An invalid configuration gives its report and the status 1, with nothing listening
/// (ADM-2.11). Everything the components emit goes through the telemetry of the program
/// (OPS-5.1); what is queued is exported when `serve` stops.
pub fn run(files: &[PathBuf]) -> Outcome {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let log = ProcessLog::new(Arc::clone(&clock));
    log.take_panics();
    match serve_files(files, &log, &clock) {
        Ok(()) => {
            log.life(STOPPED);
            Outcome::new(String::new(), 0)
        }
        Err(report) => Outcome::new(log.report(&report), 1),
    }
}

/// Serves the configuration `files` until a stop signal, writing its steps to `log`.
///
/// # Errors
///
/// The report of the failure: that of an invalid configuration, or the line of the start-up.
fn serve_files(files: &[PathBuf], log: &ProcessLog, clock: &Arc<dyn Clock>) -> Result<(), String> {
    let configuration = load(files, &reference_schema().schema).map_err(|report| report.text())?;
    if !configuration.default_choices.is_empty() {
        let choices = configuration.default_choices.join(", ");
        log.life(&format!("{DEFAULT_CHOICES}{choices}"));
    }
    if configuration.limits.memory.is_exceeded() {
        return Err(ServeFailure::MemoryBudget.line());
    }
    let telemetry = telemetry(configuration.telemetry.as_ref()).map_err(ServeFailure::line)?;
    let served = tracing::dispatcher::with_default(telemetry.dispatch(), || {
        serve_until_signal(configuration, log, clock)
    });
    match served {
        Ok(signaled_at) => {
            let elapsed = clock.now_monotonic().duration_since(signaled_at);
            telemetry.shutdown_within(stop::TOTAL.saturating_sub(elapsed));
            Ok(())
        }
        Err(failure) => {
            telemetry.shutdown();
            Err(failure.line())
        }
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

/// Serves on a runtime of its own until a stop signal, which it listens for first, and returns
/// when it arrived. The worker binary is checked before anything starts (OPS-1.1); the first
/// publication is adopted before the door starts, and the pointer is read again every
/// `sessions.publication_poll_seconds` (SES-6.1, SES-6.2).
fn serve_until_signal(
    configuration: Configuration,
    log: &ProcessLog,
    clock: &Arc<dyn Clock>,
) -> Result<MonotonicInstant, ServeFailure> {
    let main = std::env::current_exe().map_err(|_| ServeFailure::WorkerMissing)?;
    let worker = worker::worker_program(&main)?;
    let dispatch = tracing::dispatcher::get_default(Clone::clone);
    let runtime = runtime(&dispatch)?;
    let signaled_at = Cell::new(clock.now_monotonic());
    let memory = configuration.limits.memory;
    let served = runtime.block_on(async {
        let mut signals = StopSignals::listen()?;
        let stopping = async {
            signals.received().await;
            signaled_at.set(clock.now_monotonic());
            log.life(STOPPING);
        };
        let starting = Box::pin(start_adopting(configuration, worker));
        let started = || {
            if memory.budget_bytes.is_none() {
                let line = format!("{DECLARED_MEMORY}{} bytes", memory.declared_bytes);
                log.error_stream(LineLevel::Info, &line);
            }
            log.life(STARTED);
        };
        let served = stop::run_replica(starting, stopping, started).await;
        // The signals are listened for until here, so that a second one changes nothing.
        drop(signals);
        served
    });
    // What still runs is past its time (ADM-10.3): the program does not wait for it.
    runtime.shutdown_background();
    served.map(|()| signaled_at.get())
}

/// [`start_serving`] with the publications adopted from the Mergus catalog of `configuration`
/// (SES-6.2); without a catalog, none is adopted (ADM-10.13).
///
/// # Errors
///
/// As [`start_serving`], and [`ServeFailure`] when the credentials of the catalog cannot be read.
async fn start_adopting(
    configuration: Configuration,
    worker: PathBuf,
) -> Result<Serving, ServeFailure> {
    let secrets = SecretReader::declared(configuration.secrets_directory.as_deref())
        .map_err(|error| secrets::failure(&error))?;
    let mergus = &configuration.mergus;
    let adoption = match &mergus.catalog {
        Some(declared) => Some(publication::AdoptionSource {
            catalog: Box::leak(Box::new(publication::open_catalog(
                declared,
                &secrets,
                Arc::new(SystemClock::new()),
            )?)),
            environment: mergus.environment.clone(),
        }),
        None => None,
    };
    let publications = Arc::new(Publications::new());
    start_serving(configuration, publications, adoption, worker).await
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

/// Builds the real components over the places and the publication offered `publications`,
/// adopting from `adoption` when there is one (SES-6.2), with the worker binary `worker`, and
/// starts the door, which it returns with what its stop closes. In development mode it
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
    let clock = ReplicaClock::system();
    Box::pin(start_serving_at(
        clock,
        configuration,
        publications,
        adoption,
        worker,
    ))
    .await
}

/// [`start_serving`] with the clock `clock` for every component of the replica (ENG-4.2). The
/// program has only the system clock; a test may give another.
///
/// # Errors
///
/// As [`start_serving`].
async fn start_serving_at(
    clock: ReplicaClock,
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
        clients,
        executor,
        startup,
        sessions,
        mergus,
        discover,
        cache,
        kept,
        ..
    } = configuration;
    warn_of_transport(&identity, &clock);
    let secrets = SecretReader::declared(secrets_directory.as_deref())
        .map_err(|error| secrets::failure(&error))?;
    let doors = tls::doors(door, &secrets)?;
    let places = data::open_places(&startup, &secrets, &clock).await?;
    clock::check(&identity, clock.clone()).await?;
    let sessions = sessions::SessionInputs {
        configuration: sessions,
        resource: identity.resource().to_owned(),
        environment: mergus.environment,
        business_time_zone: startup.business_time_zone.clone(),
    };
    let issuers = ComparedIssuers::of(&identity).map_err(|_| ServeFailure::TrustBundleInvalid)?;
    let first_stages = Arc::new(RequestPath::new(components(identity, &secrets, &clock)?));
    let discover = installation::DiscoverInputs::new(discover, doors.turned_on());
    let inputs = data::DataInputs {
        clock,
        startup: &startup,
        limits,
        executor,
        places,
        secrets: &secrets,
        publications,
        adoption,
        poll_interval: mergus.poll_interval,
        worker,
        sessions,
        issuers,
        discover,
        cache,
        kept,
    };
    door::start_door(doors, first_stages, inputs, clients).await
}

/// Says at the time of `clock` when the installation does without encrypted transport.
fn warn_of_transport(identity: &IdentitySettings, clock: &ReplicaClock) {
    if let Some(warning) = transport_warning(identity.installation_transport()) {
        ProcessLog::new(clock.shared()).error_stream(LineLevel::Warn, warning);
    }
}

/// The clock `clock`, the real randomness, the key source and the introspection with their
/// HTTPS client (IDN-2.4a), the JWT validator, the test issuer in development mode, and the
/// standard-error sink. The client secrets of introspection are read with `secrets`.
fn components(
    identity: IdentitySettings,
    secrets: &SecretReader,
    clock: &ReplicaClock,
) -> Result<Components, ServeFailure> {
    let randomness = Arc::new(SystemRandomness::new());
    let mode = identity.installation_transport();
    let secrets = secrets::introspection_secrets(&identity, secrets)?;
    let transport = HyperTransport::new(mode, identity.tls_trust_bundle())?;
    let introspector =
        Introspector::new(&identity, &secrets, transport.clone(), clock.clone(), mode);
    let keys = FetchedKeySource::new(&identity, transport, clock.clone(), mode);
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
        clock: clock.shared(),
        randomness,
        validator,
        events: Arc::new(StandardErrorSink::new(clock.shared())),
        development,
    })
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod consistency_tests;
