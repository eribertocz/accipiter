//! The constraints of identity, of the API door, of the telemetry endpoint, of the limits, of
//! the executor and of the Mergus catalog, and the settings they build (IDN-2, IDN-9.5, IDN-11.2,
//! IDN-12.3, IDN-12.4, API-1.4, API-2.2, API-2.6, ADM-2.12, LIM-1.1, OPS-4.1, OPS-5.1, EXD-1.6,
//! SES-6.2).

use std::net::SocketAddr;
use std::path::PathBuf;

use accipiter_door_api::{
    AllowedOrigins, ApiDoorSettings, DoorSwitch, ForwardedForHeader, ResourceMetadata,
    SettingsError, Transport,
};
use accipiter_executor_duckdb::ExecutorSettings;
use accipiter_identity::{Environment, IdentitySettings, RawIdentitySection};
use accipiter_limits::LaneLimits;
use toml::{Table, Value};

use super::form::{development_mode, door_enabled, table_at};
use super::limits::lane_limits;
use super::merged::Found;
use super::mergus::{MergusSettings, form_findings, mergus};
use super::problem::Problem;
use super::sessions::{SessionConfiguration, sessions};
use super::startup::{StartupSettings, startup};
use crate::telemetry::{EndpointProblem, OtlpEndpoint};

/// A valid configuration, with the settings of each component it configures.
#[derive(Debug)]
pub struct Configuration {
    /// The trusted issuers, and the test issuer in development mode.
    pub identity: IdentitySettings,
    /// The API door, turned on or off.
    pub door: DoorSwitch,
    /// Where the general stream of observability goes; without it, nothing is exported
    /// (OPS-5.1).
    pub telemetry: Option<OtlpEndpoint>,
    /// `secrets.directory`: the secrets directory (OPS-4.1), required in 0.3.0 (ADM-2.9). It
    /// holds the client secrets of introspection (IDN-9.5) and the credentials of the Mergus
    /// catalog.
    pub secrets_directory: Option<PathBuf>,
    /// The Mergus catalog whose publication is adopted at start-up (SES-6.2).
    pub mergus: MergusSettings,
    /// The limits of the one lane of 0.3.0 (LIM-1.1).
    pub limits: LaneLimits,
    /// The settings of the `DuckDB` executor (EXD-1.6, EXD-1.7).
    pub executor: ExecutorSettings,
    /// What the real components of the request path take at start-up.
    pub startup: StartupSettings,
    /// The settings of sessions (SES-2.9, SES-3, OPS-3.3).
    pub sessions: SessionConfiguration,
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
    let door = door(table, metadata, &mut found);
    let telemetry = telemetry(table, &mut found);
    let mergus = mergus(table, &mut found);
    let secrets_directory = secrets_directory(table, identity.as_ref(), &mut found);
    let limits = lane_limits(table, &mut found);
    let executor: Option<ExecutorSettings> = super::executor::executor(table, &mut found);
    let sessions = sessions(table, &mut found);
    if mergus.is_none() {
        // A missing key the form check reports, when the settings are built without it.
        form_findings(table, &mut found);
    }
    let startup = startup(table, mergus.as_ref().map(|mergus| &mergus.endpoint));
    if startup.is_none() {
        // A missing key the form check reports, when the settings are built without it.
        super::startup::form_findings(table, &mut found);
    }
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
            secrets_directory,
            mergus,
            limits,
            executor,
            startup,
            sessions,
        }),
        _ => Err(found),
    }
}

/// `secrets.directory`; `required` when an issuer of `identity` declares introspection, whose
/// client secret is read from it (IDN-9.5, OPS-4.1a, ADM-2.9).
fn secrets_directory(
    table: &Table,
    identity: Option<&IdentitySettings>,
    found: &mut Vec<Found>,
) -> Option<PathBuf> {
    let directory = table_at(table, "secrets")
        .and_then(|secrets| secrets.get("directory"))
        .and_then(Value::as_str)
        .map(PathBuf::from);
    let introspects = identity.is_some_and(|identity| {
        identity
            .issuers()
            .iter()
            .any(|issuer| issuer.introspection_secret().is_some())
    });
    if introspects && directory.is_none() {
        found.push(("secrets.directory".to_owned(), Problem::Required));
    }
    directory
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
    match IdentitySettings::check(raw, environment(table)) {
        Ok(settings) => Some(settings),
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

fn door_error(error: &SettingsError) -> Found {
    (error.key().to_owned(), Problem::Door(error.problem()))
}

/// The protected resource metadata, served by the advertised issuers (IDN-11.2). The resource
/// is checked even when the identity settings are not valid.
fn metadata(
    table: &Table,
    identity: Option<&IdentitySettings>,
    found: &mut Vec<Found>,
) -> Option<ResourceMetadata> {
    let section = table_at(table, "identity");
    let resource = section
        .and_then(|section| section.get("resource"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let name = section
        .and_then(|section| section.get("resource_name"))
        .and_then(Value::as_str);
    let servers: Vec<String> = identity
        .map_or(&[][..], IdentitySettings::issuers)
        .iter()
        .filter(|issuer| issuer.advertise())
        .map(|issuer| issuer.issuer().to_owned())
        .collect();
    ResourceMetadata::new(resource, &servers, name)
        .map_err(|error| found.push(door_error(&error)))
        .ok()
}

/// The strings of the list at `key` of `table`.
fn strings(table: &Table, key: &str) -> Vec<String> {
    table
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// The door switch; turned on, its settings (API-1.4, API-2.2, API-2.6, IDN-12.4).
fn door(
    table: &Table,
    metadata: Option<ResourceMetadata>,
    found: &mut Vec<Found>,
) -> Option<DoorSwitch> {
    if !door_enabled(table) {
        return Some(DoorSwitch::Off);
    }
    let api = table_at(table, "doors").and_then(|doors| table_at(doors, "api"));
    let listen = api
        .and_then(|api| api.get("listen"))
        .and_then(Value::as_str)
        .and_then(|listen| listen.parse::<SocketAddr>().ok());
    // The form stage reports a missing or malformed `listen` first; a problem is pushed here
    // too, so that the report never ends without a line.
    let (Some(api), Some(listen)) = (api, listen) else {
        found.push(("doors.api.listen".to_owned(), Problem::Required));
        return None;
    };
    if development_mode(table) && !listen.ip().is_loopback() {
        found.push(("doors.api.listen".to_owned(), Problem::LoopbackRequired));
    }
    let origins = AllowedOrigins::new(strings(api, "allowed_origins"))
        .map_err(|error| found.push(door_error(&error)))
        .ok();
    let tls = table_at(api, "tls");
    if tls.and_then(|tls| tls.get("mode")).and_then(Value::as_str) == Some("direct") {
        found.push(("doors.api.tls.mode".to_owned(), Problem::NotYetAvailable));
    }
    let forwarded_for_header = tls
        .and_then(|tls| tls.get("forwarded_for_header"))
        .and_then(Value::as_str)
        .and_then(|name| ForwardedForHeader::new(name).ok());
    Some(DoorSwitch::On(ApiDoorSettings {
        listen,
        allowed_origins: origins?,
        transport: Transport::Upstream {
            forwarded_for_header,
        },
        metadata: metadata?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use accipiter_door_api::SettingsProblem;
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
        let DoorSwitch::On(settings) = configuration.door else {
            panic!("the door is on")
        };
        assert_eq!(settings.listen, "127.0.0.1:0".parse().unwrap());
        assert!(matches!(settings.transport, Transport::Upstream { .. }));
    }

    #[test]
    fn api_1_4_without_enabled_the_door_is_off() {
        let text = VALID.replace("enabled = true\n", "");
        let configuration = build(&table(&text)).unwrap();
        assert!(matches!(configuration.door, DoorSwitch::Off));
    }

    #[test]
    fn adm_2_11_each_constraint_of_identity_and_the_door_is_a_problem() {
        let text = VALID
            .replace("environment = \"test\"\n", "")
            .replace("https://a.test.example", "http://a.test.example")
            .replace("\n[doors.api]", "\ndev_issuer = true\n[doors.api]")
            .replace("127.0.0.1:0", "0.0.0.0:8443")
            .replace("https://c.test.example", "*")
            .replace("\"upstream\"", "\"direct\"");
        assert_eq!(
            problems(&text),
            vec![
                (
                    "doors.api.allowed_origins[0]".to_owned(),
                    Problem::Door(SettingsProblem::WildcardOrigin)
                ),
                ("doors.api.listen".to_owned(), Problem::LoopbackRequired),
                ("doors.api.tls.mode".to_owned(), Problem::NotYetAvailable),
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
}
