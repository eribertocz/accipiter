//! `accipiter serve`: the observability, the adoption of the publications, the real components,
//! the API door, and the wait for the stop signal (ADM-2.12, API-1.4, API-2.2, IDN-9, IDN-12.4,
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
//! of the audit log (AUD-7.1), and the door. On the stop signal the door stops, then the audit
//! log writes the final record of its chain and the last seal (AUD-6.4).

mod audit;
mod clock;
pub mod data;
mod failure;
mod forward;
mod issuers;
pub mod keys;
pub mod publication;
mod secrets;
pub mod sessions;
mod time_zones;
mod timestamps;
mod tls;
pub mod verify;

use std::future::{Future, poll_fn};
use std::path::PathBuf;
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;

use accipiter_core::{
    Components, DevelopmentTokenIssuer, RequestPath, SystemClock, SystemRandomness, TokenValidator,
};
use accipiter_door_api::ApiDoor;
use accipiter_identity::{
    ComparedIssuers, DevelopmentIssuer, DevelopmentMode, FetchedKeySource, HyperTransport,
    IdentitySettings, Introspector, JwtValidator,
};

use accipiter_session::Publications;
use accipiter_storage::secrets::SecretReader;

use crate::Outcome;
use crate::configuration::{Configuration, load, reference_schema};
use crate::events::StandardErrorSink;
use crate::telemetry::{EXCHANGE_TIME, ExportFailure, OtlpEndpoint, Telemetry};
pub use failure::ServeFailure;

/// The warning written to standard error at every start in development mode (IDN-12.4).
const DEVELOPMENT_WARNING: &str = "WARNING: development mode: the test issuer accepts tokens from POST /dev/token; never use it in production\n";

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
/// pointer is read again every `sessions.publication_poll_seconds` (SES-6.1, SES-6.2).
fn serve_until_signal(configuration: Configuration) -> Result<(), ServeFailure> {
    let main = std::env::current_exe().map_err(|_| ServeFailure::WorkerMissing)?;
    let worker = data::worker_program(&main)?;
    let dispatch = tracing::dispatcher::get_default(Clone::clone);
    runtime(&dispatch).and_then(|runtime| {
        runtime.block_on(async {
            let secrets = SecretReader::declared(configuration.secrets_directory.as_deref())
                .map_err(|error| secrets::failure(&error))?;
            let clock = Arc::new(SystemClock::new());
            let catalog = publication::open_catalog(&configuration.mergus, &secrets, clock)?;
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
) -> Result<data::Serving, ServeFailure> {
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
    let secrets = SecretReader::declared(secrets_directory.as_deref())
        .map_err(|error| secrets::failure(&error))?;
    let door = tls::door_switch(door, &secrets)?;
    let places = data::open_places(&startup, &secrets).await?;
    clock::check(&identity).await?;
    let sessions = sessions::SessionInputs {
        configuration: sessions,
        resource: identity.resource().to_owned(),
        environment: mergus.environment,
        business_time_zone: startup.business_time_zone.clone(),
    };
    let issuers = ComparedIssuers::of(&identity).map_err(|_| ServeFailure::TrustBundleInvalid)?;
    let first_stages = Arc::new(RequestPath::new(components(identity, &secrets)?));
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
        issuers,
    };
    data::start_door(door, first_stages, inputs).await
}

/// The system clock, the real randomness, the key source and the introspection with their
/// HTTPS client (IDN-2.4a), the JWT validator, the test issuer in development mode, and the
/// standard-error sink. The client secrets of introspection are read with `secrets`.
fn components(
    identity: IdentitySettings,
    secrets: &SecretReader,
) -> Result<Components, ServeFailure> {
    let randomness = Arc::new(SystemRandomness::new());
    let mode = identity.development_mode();
    let secrets = secrets::introspection_secrets(&identity, secrets)?;
    let transport = HyperTransport::new(mode, identity.tls_trust_bundle())?;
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
