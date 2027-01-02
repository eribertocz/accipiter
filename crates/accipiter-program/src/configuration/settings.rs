//! The constraints of identity, of the doors, of the telemetry endpoint, of the limits, of
//! the executor, of the Mergus catalog and of forwarding the audit log, and the settings they
//! build (IDN-2, IDN-9.5, IDN-11.2, IDN-12.3, IDN-12.4, API-1.4, API-2.2, API-2.6, ADM-2.12,
//! LIM-1.1, LIM-2, OPS-4.1, OPS-5.1, EXD-1.6, SES-6.2, AUD-8.7, DIS-1.9, CCH-11.1).

use std::num::NonZeroU64;
use std::path::PathBuf;
use std::time::Duration;

use accipiter_core::ClientLimits;
use accipiter_executor_duckdb::ExecutorSettings;
use accipiter_http::ResourceMetadata;
use accipiter_identity::{
    Environment, IdentitySettings, InstallationTransport, RawIdentitySection,
};
use accipiter_limits::{LimitsSettings, share};
use accipiter_ports::DiscoverSettings;
use accipiter_storage::places::S3Endpoint;
use toml::{Table, Value};

use super::api_answers::{ApiAnswers, api_answers};
use super::audit_forward;
use super::cache::{CacheConfiguration, cache};
use super::clients::client_limits;
use super::discover::discover;
use super::door::{DoorDeclaration, DoorsMetadata, door, door_error};
use super::form::{development_mode, installation_transport, resource, table_at};
use super::jobs::{JobsConfiguration, jobs};
use super::limits::{LANES, limits};
use super::mcp_door::{mcp_metadata, mcp_resource};
use super::merged::Found;
use super::mergus::{MergusSettings, endpoint, form_findings, mergus};
use super::problem::Problem;
use super::secret_files::SecretFile;
use super::sessions::{SessionConfiguration, sessions};
use super::startup::{StartupSettings, startup};
use crate::telemetry::{EndpointProblem, OtlpEndpoint};

/// A valid configuration, with the settings of each component it configures.
#[derive(Debug)]
pub struct Configuration {
    /// The trusted issuers, and the test issuer in development mode.
    pub identity: IdentitySettings,
    /// The API door, turned on or off, with its TLS still unread (API-2.2).
    pub door: DoorDeclaration,
    /// Where the general stream of observability goes; without it, nothing is exported
    /// (OPS-5.1).
    pub telemetry: Option<OtlpEndpoint>,
    /// `secrets.directory`: the secrets directory (OPS-4.1), present when a key uses
    /// `secret:<name>` (ADM-10.5).
    pub secrets_directory: Option<PathBuf>,
    /// The secrets named by the path of their file (ADM-10.5).
    pub secret_files: Vec<SecretFile>,
    /// The choices of the company that took their default, each as `<key> = <value>`
    /// (ADM-10.12).
    pub default_choices: Vec<String>,
    /// The Mergus catalog whose publication is adopted at start-up, if any (SES-6.2, ADM-10.13).
    pub mergus: MergusSettings,
    /// `[limits]`: the lanes with worker processes and their limits (LIM-1.1, LIM-2).
    pub limits: LimitsSettings,
    /// What the clients of the replica may take of it (LIM-7.3, LIM-10).
    pub clients: ClientLimits,
    /// The settings of the `DuckDB` executor (EXD-1.6, EXD-1.7).
    pub executor: ExecutorSettings,
    /// What the real components of the request path take at start-up.
    pub startup: StartupSettings,
    /// The settings of sessions (SES-2.9, SES-3, OPS-3.3).
    pub sessions: SessionConfiguration,
    /// The limits of the discover functions (DIS-1.9).
    pub discover: DiscoverSettings,
    /// The result cache (CCH-11.1).
    pub cache: CacheConfiguration,
    /// What is kept of the requests in the work place.
    pub kept: KeptConfiguration,
}

/// What a replica keeps of its requests in the work place.
#[derive(Clone, Debug)]
pub struct KeptConfiguration {
    /// The jobs; `None` without them (JOB-1.6).
    pub jobs: Option<JobsConfiguration>,
    /// `doors.api.request_status_ttl_seconds`: how long the status of a request is kept
    /// (API-6.4).
    pub status_retention: Duration,
}

impl KeptConfiguration {
    /// `jobs`, with the retention that `answers` declare.
    const fn new(jobs: Option<JobsConfiguration>, answers: &ApiAnswers) -> Self {
        Self {
            jobs,
            status_retention: answers.status_retention,
        }
    }
}

/// Builds the settings of a merged configuration whose form is valid.
///
/// # Errors
///
/// Every constraint problem found, unordered.
pub fn build(table: &Table) -> Result<Configuration, Vec<Found>> {
    let mut found = Vec::new();
    let identity = identity(table, &mut found);
    let metadata = metadata(table, identity.as_ref(), &mut found);
    let answers = api_answers(table, &mut found);
    let door = door(table, metadata, answers.held_bytes, &mut found);
    let telemetry = telemetry(table, &mut found);
    audit_forward::findings(table, &mut found);
    let endpoint = endpoint(table, &mut found);
    let mergus = catalog(table, endpoint.as_ref(), &mut found);
    let cache = cache(table, &mut found);
    let limits = limits(table, identity.as_ref(), cache.in_memory(), &mut found);
    let jobs = jobs(table, limits.as_ref(), &cache, answers.batches, &mut found);
    let kept = KeptConfiguration::new(jobs, &answers);
    let executor = super::executor::executor(table, &mut found);
    let sessions = sessions(table, &mut found);
    let discover = discover(table, most_limited(table, limits.as_ref()), &mut found);
    let startup = reported_startup(table, endpoint.as_ref(), &mut found);
    match (
        identity,
        door,
        limits.zip(executor),
        mergus,
        startup.zip(sessions),
    ) {
        (
            Some(identity),
            Some(door),
            Some((limits, executor)),
            Some(mergus),
            Some((startup, sessions)),
        ) if found.is_empty() => Ok(Configuration {
            identity,
            door,
            telemetry,
            secrets_directory: secrets_directory(table),
            secret_files: Vec::new(),
            default_choices: Vec::new(),
            mergus,
            limits,
            clients: client_limits(table),
            executor,
            startup,
            sessions,
            discover,
            cache,
            kept,
        }),
        _ => Err(found),
    }
}

/// The requests per minute of a user that one replica admits in the most limited lane of
/// `limits` that has users (DIS-9.1a, LIM-4.5, LIM-2.4b).
fn most_limited(table: &Table, limits: Option<&LimitsSettings>) -> Option<NonZeroU64> {
    let replicas = super::startup::expected_replicas(table).unwrap_or(NonZeroU64::MIN);
    let lanes = limits?.lanes.iter();
    let least = lanes
        .filter(|(lane, _)| LANES.contains(&lane.as_str()))
        .map(|(_, lane)| lane.limits.requests_per_minute)
        .min()?;
    Some(share(least, replicas))
}

/// The Mergus catalog, with what the form check reports when it cannot be built.
fn catalog(
    table: &Table,
    endpoint: Option<&S3Endpoint>,
    found: &mut Vec<Found>,
) -> Option<MergusSettings> {
    let mergus = mergus(table, endpoint, found);
    if mergus.is_none() {
        // A missing key the form check reports, when the settings are built without it.
        form_findings(table, found);
    }
    mergus
}

/// The start-up settings, with what the form check reports when they cannot be built.
fn reported_startup(
    table: &Table,
    endpoint: Option<&S3Endpoint>,
    found: &mut Vec<Found>,
) -> Option<StartupSettings> {
    let startup = startup(table, endpoint);
    if startup.is_none() {
        // A missing key the form check reports, when the settings are built without it.
        super::startup::form_findings(table, found);
    }
    startup
}

/// `secrets.directory`; the form check reports a missing one (ADM-10.5).
fn secrets_directory(table: &Table) -> Option<PathBuf> {
    table_at(table, "secrets")
        .and_then(|secrets| secrets.get("directory"))
        .and_then(Value::as_str)
        .map(PathBuf::from)
}

/// `telemetry.otlp_endpoint`: an HTTPS address, or an HTTP one in development mode (OPS-5.1).
fn telemetry(table: &Table, found: &mut Vec<Found>) -> Option<OtlpEndpoint> {
    let address = table_at(table, "telemetry")
        .and_then(|telemetry| telemetry.get("otlp_endpoint"))
        .and_then(Value::as_str)?;
    OtlpEndpoint::new(address, development_mode(table))
        .map_err(|problem| {
            let problem = match problem {
                EndpointProblem::HttpsRequired => Problem::TelemetryHttpsRequired,
                EndpointProblem::NotAnAddress => Problem::ValueNotAllowed,
            };
            found.push(("telemetry.otlp_endpoint".to_owned(), problem));
        })
        .ok()
}

/// `environment`; without it, production (ADM-2.9, PRI-3).
fn environment(table: &Table) -> Environment {
    match table.get("environment").and_then(Value::as_str) {
        Some("test") => Environment::Test,
        Some("development") => Environment::Development,
        _ => Environment::Production,
    }
}

fn identity(table: &Table, found: &mut Vec<Found>) -> Option<IdentitySettings> {
    let section = table_at(table, "identity").cloned().unwrap_or_default();
    let Ok(raw) = Value::Table(section).try_into::<RawIdentitySection>() else {
        found.push(("identity".to_owned(), Problem::ValueNotAllowed));
        return None;
    };
    match IdentitySettings::check_with(raw, environment(table), installation_transport(table)) {
        // The lanes that the limits prepare depend on the doors that are on (MCP-1.4, LIM-2.5a).
        Ok(settings) => Some(match mcp_resource(table) {
            Some(resource) => settings.with_mcp_resource(resource.to_owned()),
            None => settings,
        }),
        Err(problems) => {
            found.extend(
                problems
                    .into_iter()
                    .map(|error| (error.key().to_owned(), Problem::Identity(error.problem()))),
            );
            None
        }
    }
}

/// The protected resource metadata of the doors, served by the advertised issuers (IDN-11.2,
/// MCP-2.4a). The resource of the API door is an HTTPS address except with plain HTTP on one computer (API-2.2a), and is checked even when
/// the identity settings are not valid.
fn metadata(
    table: &Table,
    identity: Option<&IdentitySettings>,
    found: &mut Vec<Found>,
) -> DoorsMetadata {
    let name = table_at(table, "identity")
        .and_then(|section| section.get("resource_name"))
        .and_then(Value::as_str);
    let servers: Vec<String> = identity
        .map_or(&[][..], IdentitySettings::issuers)
        .iter()
        .filter(|issuer| issuer.advertise())
        .map(|issuer| issuer.issuer().to_owned())
        .collect();
    let document = match installation_transport(table) {
        InstallationTransport::OneComputer => ResourceMetadata::on_one_computer,
        InstallationTransport::Https | InstallationTransport::Development => ResourceMetadata::new,
    };
    let api = document(resource(table), &servers, name)
        .map_err(|error| found.push(door_error(&error)))
        .ok();
    let mcp = mcp_metadata(table, &servers, name, found);
    DoorsMetadata { api, mcp }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::configuration::{DeclaredDoor, TlsDeclaration};
    use accipiter_http::SettingsProblem;
    use accipiter_identity::ConfigurationProblem;

    const VALID: &str = "environment = \"test\"\n[identity]\nresource = \"https://a.test.example\"\n\
                         [doors.api]\nenabled = true\nlisten = \"127.0.0.1:0\"\n\
                         allowed_origins = [\"https://c.test.example\"]\n\
                         [doors.api.tls]\nmode = \"upstream\"\n";

    fn table(text: &str) -> Table {
        format!(
            "{}{text}{}{}{}{}",
            super::super::BUSINESS_TIME_ZONE,
            super::super::GENERAL_LIMITS,
            super::super::MERGUS_CATALOG,
            super::super::STARTUP_KEYS,
            super::super::SESSION_KEYS
        )
        .parse()
        .unwrap()
    }

    fn problems(text: &str) -> Vec<Found> {
        let mut found = build(&table(text)).unwrap_err();
        found.sort_by(|left, right| left.0.cmp(&right.0));
        found
    }

    #[test]
    fn api_2_2_upstream_mode_builds_a_door_on_the_interface_given() {
        let configuration = build(&table(VALID)).unwrap();
        let DoorDeclaration::On(settings) = configuration.door else {
            panic!("the door is on")
        };
        assert_eq!(settings.listen, "127.0.0.1:0".parse().unwrap());
        assert!(matches!(settings.tls, TlsDeclaration::Upstream { .. }));
    }

    /// [`VALID`] in direct mode, with `tls` after the mode.
    fn direct(tls: &str) -> String {
        VALID.replace("\"upstream\"\n", &format!("\"direct\"\n{tls}"))
    }

    #[test]
    fn api_2_2_direct_mode_names_its_certificate_file_and_its_key_secret() {
        let text = direct("certificate = \"tls/cert.pem\"\nprivate_key = \"secret:tls_key\"\n");
        let configuration = build(&table(&text)).unwrap();
        let DoorDeclaration::On(door) = configuration.door else {
            panic!("the door is on")
        };
        let DeclaredDoor { tls, .. } = *door;
        let TlsDeclaration::Direct {
            certificate,
            private_key,
        } = tls
        else {
            panic!("direct mode")
        };
        assert_eq!(certificate, PathBuf::from("tls/cert.pem"));
        assert_eq!(private_key.as_str(), "tls_key");
    }

    #[test]
    fn adm_2_9c_direct_mode_is_available_and_its_key_names_one_file() {
        let text = direct("certificate = \"c.pem\"\nprivate_key = \"secret:a/b\"\n");
        assert_eq!(
            problems(&text),
            vec![(
                "doors.api.tls.private_key".to_owned(),
                Problem::ValueNotAllowed
            )]
        );
    }

    #[test]
    fn adm_2_9c_upstream_mode_reads_no_certificate_or_key() {
        let text = VALID.replace(
            "\"upstream\"\n",
            "\"upstream\"\ncertificate = \"c.pem\"\nprivate_key = \"secret:a/b\"\n",
        );
        assert!(build(&table(&text)).is_ok());
    }

    #[test]
    fn api_1_4_without_enabled_the_door_is_off() {
        let text = VALID.replace("enabled = true\n", "");
        let configuration = build(&table(&text)).unwrap();
        assert!(matches!(configuration.door, DoorDeclaration::Off));
    }

    #[test]
    fn adm_2_11_each_constraint_of_identity_and_the_door_is_a_problem() {
        let text = VALID
            .replace("environment = \"test\"\n", "")
            .replace("https://a.test.example", "http://a.test.example")
            .replace("\n[doors.api]", "\ndev_issuer = true\n[doors.api]")
            .replace("127.0.0.1:0", "0.0.0.0:8443")
            .replace("https://c.test.example", "*");
        assert_eq!(
            problems(&text),
            vec![
                (
                    "doors.api.allowed_origins[0]".to_owned(),
                    Problem::Door(SettingsProblem::WildcardOrigin)
                ),
                ("doors.api.listen".to_owned(), Problem::LoopbackRequired),
                (
                    "identity.dev_issuer".to_owned(),
                    Problem::Identity(ConfigurationProblem::DevelopmentIssuerInProduction)
                ),
                (
                    "identity.resource".to_owned(),
                    Problem::Door(SettingsProblem::HttpsRequired)
                ),
            ]
        );
    }

    #[test]
    fn ops_5_1_an_http_endpoint_outside_development_mode_is_a_problem() {
        let text = format!("{VALID}[telemetry]\notlp_endpoint = \"http://127.0.0.1:4318\"\n");
        assert_eq!(
            problems(&text),
            vec![(
                "telemetry.otlp_endpoint".to_owned(),
                Problem::TelemetryHttpsRequired
            )]
        );
        let text = text.replace("http://", "otel://");
        assert_eq!(
            problems(&text),
            vec![(
                "telemetry.otlp_endpoint".to_owned(),
                Problem::ValueNotAllowed
            )]
        );
    }

    #[test]
    fn ops_5_1_without_the_key_nothing_is_exported() {
        let configuration = build(&table(VALID)).unwrap();
        assert_eq!(configuration.telemetry, None);
        let text = format!("{VALID}[telemetry]\notlp_endpoint = \"https://o.test.example\"\n");
        let configuration = build(&table(&text)).unwrap();
        assert!(configuration.telemetry.is_some());
    }

    #[test]
    fn dis_9_1a_the_fields_searched_fit_in_what_one_replica_admits() {
        let fields: Vec<String> = (0..10).map(|field| format!("\"SALES.F{field}\"")).collect();
        let fields = fields.join(", ");
        let with = |replicas: u64| {
            format!(
                "{VALID}[discover]\nvalue_search_fields = [{fields}]\n\
                 [deployment]\nexpected_replicas = {replicas}\n"
            )
        };
        assert!(build(&table(&with(1))).is_ok());
        // Each of 12 replicas admits 10 of the 120 requests per minute (LIM-4.5).
        assert_eq!(problems(&with(12)).len(), 1);
    }
}
