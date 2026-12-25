//! `accipiter check --connect`: after a valid configuration, one line per target it reaches,
//! in the order of ADM-2.4a, `ok <target>` or `FAIL <target> <code>`.
//!
//! Every target is checked, even after a failure, and each check only reads: the keys of the
//! issuers, the files of the data sources, a listing of the places, the secrets, the pointer of
//! the active model and the publication of the Mergus catalog. Nothing is written anywhere, and
//! no alarm is raised.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use accipiter_contracts::codes::{ErrorCode, IdentityCause, StartupCode};
use accipiter_core::interfaces::ActiveModelState;
use accipiter_core::{Clock, SystemClock};
use accipiter_executor_duckdb::check_source;
use accipiter_identity::{HyperTransport, IdentitySettings, issuer_reachability};
use accipiter_ports::ModelRegistry;
use accipiter_semantic::{DurableModelRegistry, SecondApprover};
use accipiter_session::{Publication, read_publication};
use accipiter_storage::places::{PlaceKind, PlaceLocation, open_place};
use accipiter_storage::secrets::{SecretError, SecretReader};

use crate::Outcome;
use crate::configuration::{
    CatalogDeclaration, Configuration, load_within_memory, reference_schema, secret_file_problems,
    secret_reference,
};
use crate::serve::publication::open_catalog;

/// The outcome of one target: `None` when it is reachable, or the code of its failure.
type Checked = Option<&'static str>;

/// One line of the report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The target, as ADM-2.4a names it.
    pub target: String,
    /// `None` for `ok`, or the code of the failure.
    pub failure: Checked,
}

impl Line {
    fn new(target: impl Into<String>, failure: Checked) -> Self {
        Self {
            target: target.into(),
            failure,
        }
    }
}

/// Runs `accipiter check --connect` with the configuration `files`. An invalid configuration
/// prints its report and checks nothing (ADM-2.11).
pub fn run(files: &[PathBuf]) -> Outcome {
    let configuration = match load_within_memory(files, &reference_schema().schema) {
        Ok(configuration) => configuration,
        Err(report) => return Outcome::new(report.text(), 1),
    };
    let mut lines = issuer_lines(&configuration.identity);
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return Outcome::new("ACC_INTERNAL: cannot start the runtime\n".to_owned(), 1);
    };
    lines.extend(runtime.block_on(async {
        let publication = configured_publication(&configuration).await;
        target_lines(&configuration, publication.as_ref()).await
    }));
    report(&lines)
}

/// The report of `lines`: exit 0 when every line is `ok`, 1 otherwise (ADM-2.4a).
pub fn report(lines: &[Line]) -> Outcome {
    let mut text = String::new();
    for line in lines {
        match line.failure {
            None => {
                let _ = writeln!(text, "ok {}", line.target);
            }
            Some(code) => {
                let _ = writeln!(text, "FAIL {} {code}", line.target);
            }
        }
    }
    let status = u8::from(lines.iter().any(|line| line.failure.is_some()));
    Outcome::new(text, status)
}

/// `issuer <id>` for each issuer, in the order of the configuration: reachable and with at least
/// one usable key, fetched as `serve` fetches them, with the operator's authorities (IDN-2.4,
/// IDN-2.4a, IDN-4.2). A file of authorities that is not valid fails every issuer with
/// `ACC_IDN_TRUST_BUNDLE_INVALID`. The test issuer of development mode has no address to reach
/// and is not listed.
pub fn issuer_lines(identity: &IdentitySettings) -> Vec<Line> {
    let unavailable = IdentityCause::KeysUnavailable.text();
    let trust_bundle = identity.tls_trust_bundle();
    let transport = match HyperTransport::new(identity.installation_transport(), trust_bundle) {
        Ok(transport) => transport,
        Err(error) => {
            let failure = error.startup_code().map_or(unavailable, StartupCode::text);
            return identity
                .issuers()
                .iter()
                .map(|issuer| Line::new(format!("issuer {}", issuer.id().as_str()), Some(failure)))
                .collect();
        }
    };
    issuer_reachability(identity, transport, SystemClock::new())
        .into_iter()
        .map(|(id, usable)| {
            Line::new(
                format!("issuer {}", id.as_str()),
                (!usable).then_some(unavailable),
            )
        })
        .collect()
}

/// Every target after the issuers, in the order of ADM-2.4a, with `publication`, the one the
/// Mergus catalog offers, if it could be read.
pub async fn target_lines(
    configuration: &Configuration,
    publication: Option<&Publication>,
) -> Vec<Line> {
    let mut lines: Vec<Line> = configuration
        .startup
        .sources
        .iter()
        .map(|name| Line::new(format!("data_source {name}"), source(publication, name)))
        .collect();
    let places = [
        ("audit_log", PlaceKind::Durable, ErrorCode::AudUnavailable),
        ("seals", PlaceKind::Seals, ErrorCode::OpsStorageUnavailable),
        (
            "work_storage",
            PlaceKind::Work,
            ErrorCode::OpsStorageUnavailable,
        ),
    ];
    for (target, kind, code) in places {
        let reachable = open(configuration, kind).await.is_some();
        lines.push(Line::new(target, (!reachable).then_some(code.text())));
    }
    lines.push(Line::new("secrets", secrets(configuration).err()));
    lines.push(Line::new("active_model", active_model(configuration).await));
    let failure = publication
        .is_none()
        .then_some(ErrorCode::RecNoDataPublication.text());
    lines.push(Line::new("publication", failure));
    lines
}

/// The data source `name`, read in `publication` (ADM-2.4a).
fn source(publication: Option<&Publication>, name: &str) -> Checked {
    let readable = publication.is_some_and(|publication| {
        let tables = accipiter_executor_duckdb::Publication::from_manifest(
            publication.manifest_id.as_str(),
            &publication.manifest(),
        );
        check_source(&tables, name).is_ok()
    });
    (!readable).then_some(ErrorCode::ExdSourceUnavailable.text())
}

/// The place `kind`, opened and listed; `None` when it cannot be.
async fn open(
    configuration: &Configuration,
    kind: PlaceKind,
) -> Option<accipiter_storage::places::Place> {
    let secrets = SecretReader::declared(configuration.secrets_directory.as_deref()).ok()?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    open_place(kind, &configuration.startup.storage, &secrets, clock)
        .await
        .ok()
}

/// The secrets store: its permissions, then every secret `serve` reads at start-up, in the form
/// of its use (OPS-4.1, OPS-4.1a), and every secret named by the path of its file (ADM-10.5).
fn secrets(configuration: &Configuration) -> Result<(), &'static str> {
    let invalid = StartupCode::OpsSecretInvalid.text();
    let directory = configuration.secrets_directory.as_deref();
    let secrets = SecretReader::declared(directory).map_err(|error| secret_code(&error))?;
    let files = secret_file_problems(&configuration.secret_files, &configuration.door);
    if let Some((_, code)) = files.first() {
        return Err(code.text());
    }
    let code = |error: SecretError| secret_code(&error);
    secrets
        .signing_key(&configuration.startup.receipt_key)
        .map_err(code)?;
    secrets
        .signing_key(&configuration.startup.seal_key)
        .map_err(code)?;
    secrets
        .encryption_key(&configuration.startup.owner_digest_key)
        .map_err(code)?;
    if let Some(CatalogDeclaration::Bucket { credentials, .. }) = &configuration.mergus.catalog {
        secrets.s3_credentials(credentials).map_err(code)?;
    }
    let storage = &configuration.startup.storage;
    for place in [&storage.durable, &storage.seals, &storage.work] {
        if let PlaceLocation::S3 { credentials, .. } = &place.location {
            secrets.s3_credentials(credentials).map_err(code)?;
        }
    }
    for issuer in configuration.identity.issuers() {
        if let Some(secret) = issuer.introspection_secret() {
            let secret = secret_reference(secret).ok_or(invalid)?;
            secrets.password(&secret).map_err(code)?;
        }
    }
    Ok(())
}

/// The code of a secret that cannot be read (ADM-2.4a).
const fn secret_code(error: &SecretError) -> &'static str {
    match error {
        SecretError::Permissions { .. } => StartupCode::OpsSecretsPermissions.text(),
        SecretError::Invalid { .. } => StartupCode::OpsSecretInvalid.text(),
    }
}

/// The active model, read from the pointer in the durable place (ADM-3.5, ADM-3.10).
async fn active_model(configuration: &Configuration) -> Checked {
    let active = match open(configuration, PlaceKind::Durable).await {
        Some(durable) => {
            let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
            let registry = DurableModelRegistry::new(durable, clock, SecondApprover::NotRequired);
            matches!(registry.active().await, Ok(ActiveModelState::Active(_)))
        }
        None => false,
    };
    (!active).then_some(ErrorCode::RecNoActiveModel.text())
}

/// The publication the pointer of `mergus.environment` names in the Mergus catalog, read and
/// checked as `serve` adopts it, without raising an alarm (SES-6.2).
pub async fn configured_publication(configuration: &Configuration) -> Option<Publication> {
    let mergus = &configuration.mergus;
    let secrets = SecretReader::declared(configuration.secrets_directory.as_deref()).ok()?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock::new());
    let catalog = open_catalog(mergus.catalog.as_ref()?, &secrets, clock).ok()?;
    read_publication(&catalog, &mergus.environment).await.ok()
}
