//! `accipiter serve`: the observability, the adoption of the publication, the real components,
//! the API door, and the wait for the stop signal (ADM-2.12, API-1.4, API-2.2, IDN-9, IDN-12.4,
//! OPS-5, SES-6.2).

mod publication;
mod secrets;

use std::future::{Future, poll_fn};
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;
use std::task::Poll;

use accipiter_core::{
    Components, DevelopmentTokenIssuer, RequestPath, SystemClock, SystemRandomness, TokenValidator,
};
use accipiter_door_api::{ApiDoor, DoorSwitch, start};
use accipiter_identity::{
    DevelopmentIssuer, DevelopmentMode, FetchedKeySource, HyperTransport, IdentitySettings,
    Introspector, JwtValidator,
};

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
    /// A client secret of introspection cannot be read as a password (OPS-4.1a, IDN-9.5).
    SecretInvalid,
}

impl ServeFailure {
    /// The line `serve` prints on standard output.
    pub const fn line(self) -> &'static str {
        match self {
            Self::Listen => "ACC_INTERNAL: cannot listen on doors.api.listen\n",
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
        }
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
        Err(failure) => Outcome::new(failure.line().to_owned(), 1),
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

/// Serves on a runtime of its own until SIGINT (Ctrl-C on Windows). The publication is adopted
/// once, before the door starts (SES-6.2).
fn serve_until_signal(configuration: Configuration) -> Result<(), ServeFailure> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| ServeFailure::Runtime)
        .and_then(|runtime| {
            runtime.block_on(async {
                // Kept while serving: the state the request path reads (REC-5.3).
                let _publications = publication::adopt_configured(
                    configuration.mergus.as_ref(),
                    configuration.secrets_directory.as_deref(),
                    Arc::new(SystemClock::new()),
                )
                .await?;
                let door = start_serving(configuration).await?;
                until_stopped(door, async {
                    tokio::signal::ctrl_c()
                        .await
                        .map_err(|_| ServeFailure::Signal)
                })
                .await
            })
        })
}

/// Builds the real components and starts the door. In development mode it first writes the
/// warning of IDN-12.4 on standard error.
///
/// # Errors
///
/// [`ServeFailure`] when a component cannot be built or the door cannot listen.
pub async fn start_serving(configuration: Configuration) -> Result<Option<ApiDoor>, ServeFailure> {
    let Configuration {
        identity,
        door,
        secrets_directory,
        ..
    } = configuration;
    if identity.development_mode() == DevelopmentMode::Enabled {
        eprint!("{DEVELOPMENT_WARNING}");
    }
    let components = components(identity, secrets_directory.as_deref())?;
    let path = Arc::new(RequestPath::new(components));
    start_door(door, path).await
}

async fn start_door(
    door: DoorSwitch,
    path: Arc<RequestPath>,
) -> Result<Option<ApiDoor>, ServeFailure> {
    start(door, path).await.map_err(|_| ServeFailure::Listen)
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
