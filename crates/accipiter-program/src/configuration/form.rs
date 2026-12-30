//! The keys the environment, the identity, the general limits, the start-up and the direct TLS
//! of the door require, and the values outside their enumeration or their form (ADM-2.3, ADM-2.9).
//!
//! These checks run on the merged table, once the schema found no problem: every value has the
//! TOML type the reference shows.

use accipiter_http::ForwardedForHeader;
use accipiter_identity::InstallationTransport;
use toml::{Table, Value};

use super::limits;
use super::listen;
use super::mcp_door;
use super::merged::Found;
use super::mergus;
use super::problem::Problem;
use super::secret_files;
use super::startup;

/// The values `environment` takes.
pub const ENVIRONMENTS: [&str; 3] = ["production", "test", "development"];

/// The keys every issuer declares (ADM-2.9). `user_type`, `lane` and `advertise` took their
/// default before when absent (ADM-10.12).
const ISSUER_KEYS: [&str; 3] = ["id", "issuer", "max_scopes"];

/// The keys of an issuer declared together or not at all; one without the other is `required`
/// on the missing key (IDN-8.3).
const ISSUER_PAIRS: [(&str, &str); 1] = [("machine_claim", "machine_claim_prefix")];

/// The enumerated keys of an issuer and the values they take.
const ISSUER_ENUMERATIONS: [(&str, &[&str]); 3] = [
    ("user_type", &["internal", "external", "machine"]),
    ("lane", &limits::LANES),
    ("sender_constraint", &["none", "dpop", LATER_VALUE]),
];

/// The value of `sender_constraint` that this version does not offer yet: it has its own problem
/// (ADM-2.12), and no report proposes it.
const LATER_VALUE: &str = "mtls";

/// The tables that this version does not read, by their dotted path: the jobs and the `ClickHouse`
/// executor of later versions (ADM-2.12).
const LATER_TABLES: [&[&str]; 2] = [&["jobs"], &["executors", "clickhouse"]];

/// The keys of the API door that this version does not read: those of the batches, and two whose
/// values are fixed until a later one (ADM-2.12).
pub const LATER_API_KEYS: [&str; 4] = [
    "batch_max_requests",
    "batch_result_ttl_seconds",
    "buffer_before_first_byte",
    "request_status_ttl_seconds",
];

/// The dotted key of the API door.
pub const API: &str = "doors.api";

/// The values `tls.mode` of a door takes.
const TLS_MODES: [&str; 2] = ["direct", "upstream"];

/// The keys `tls.mode = "direct"` requires; with `"upstream"` they are not read
/// (ADM-2.9, API-2.2).
const DIRECT_KEYS: [&str; 2] = ["certificate", "private_key"];

/// The table at `key` of `table`, if any.
pub fn table_at<'a>(table: &'a Table, key: &str) -> Option<&'a Table> {
    table.get(key).and_then(Value::as_table)
}

/// `[doors.api]`, if any.
pub fn api_door(table: &Table) -> Option<&Table> {
    table_at(table_at(table, "doors")?, "api")
}

/// `identity.resource`, or nothing when it is absent.
pub fn resource(table: &Table) -> &str {
    table_at(table, "identity")
        .and_then(|identity| identity.get("resource"))
        .and_then(Value::as_str)
        .unwrap_or_default()
}

/// The transport of the installation, read from its address, the port of its door and
/// `identity.dev_issuer` (API-2.2a, IDN-12.2).
pub fn installation_transport(table: &Table) -> InstallationTransport {
    let dev_issuer = table_at(table, "identity")
        .and_then(|identity| identity.get("dev_issuer"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let port = api_door(table)
        .and_then(listen::listen)
        .map(|(address, _)| address.port());
    InstallationTransport::read(resource(table), dev_issuer, port)
}

/// Whether development mode is asked for: `identity.dev_issuer = true` (IDN-12.2).
pub fn development_mode(table: &Table) -> bool {
    installation_transport(table) == InstallationTransport::Development
}

/// Whether the API door is turned on: `doors.api.enabled = true`; without it the door does not
/// listen (API-1.4, PRI-3).
pub fn door_enabled(table: &Table) -> bool {
    api_door(table)
        .and_then(|api| api.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Whether the doors of the installation are encrypted, by themselves or by the equipment in front.
/// An `http://` address asks for a door without TLS, so its own problem is the one to report
/// (API-2.2a).
pub fn encrypts(table: &Table) -> bool {
    installation_transport(table) == InstallationTransport::Https
        && !resource(table).starts_with("http://")
}

/// Every missing required key and every value outside its enumeration or its form.
pub fn form_findings(table: &Table) -> Vec<Found> {
    let mut found = Vec::new();
    enumerated(
        table,
        "environment",
        "environment",
        &ENVIRONMENTS,
        &mut found,
    );
    later_keys(table, &mut found);
    identity(table, &mut found);
    door(table, &mut found);
    mcp_door::form_findings(table, &mut found);
    limits::form_findings(table, &mut found);
    mergus::form_findings(table, &mut found);
    startup::form_findings(table, &mut found);
    secret_files::directory_findings(table, &mut found);
    super::revocations::form_findings(table, &mut found);
    super::cache::form_findings(table, &mut found);
    found
}

/// Reports each table of [`LATER_TABLES`] and each key of [`LATER_API_KEYS`] that is present,
/// whatever it holds, as `not yet available` (ADM-2.12).
fn later_keys(table: &Table, found: &mut Vec<Found>) {
    for path in LATER_TABLES {
        let mut keys = path.iter();
        let first = keys.next().and_then(|key| table.get(*key));
        if keys.fold(first, |value, key| value?.get(*key)).is_some() {
            found.push((path.join("."), Problem::NotYetAvailable));
        }
    }
    for key in LATER_API_KEYS {
        if api_door(table).is_some_and(|api| api.contains_key(key)) {
            found.push((format!("{API}.{key}"), Problem::NotYetAvailable));
        }
    }
}

/// Reports `value not allowed` for the string at `key` of `table` when it is not in `allowed`,
/// with those values (ADM-2.11a).
pub fn enumerated(
    table: &Table,
    key: &str,
    path: &str,
    allowed: &[&'static str],
    found: &mut Vec<Found>,
) {
    if let Some(text) = table.get(key).and_then(Value::as_str)
        && !allowed.contains(&text)
    {
        let offered = allowed
            .iter()
            .copied()
            .filter(|value| *value != LATER_VALUE);
        found.push((path.to_owned(), Problem::ValueNotIn(offered.collect())));
    }
}

fn identity(table: &Table, found: &mut Vec<Found>) {
    let identity = table_at(table, "identity");
    if identity.is_none_or(|identity| !identity.contains_key("resource")) {
        found.push(("identity.resource".to_owned(), Problem::Required));
    }
    let issuers = identity
        .and_then(|identity| identity.get("issuers"))
        .and_then(Value::as_array);
    for (index, issuer) in issuers.into_iter().flatten().enumerate() {
        let Some(issuer) = issuer.as_table() else {
            continue;
        };
        let prefix = format!("identity.issuers[{index}]");
        for key in ISSUER_KEYS {
            if !issuer.contains_key(key) {
                found.push((format!("{prefix}.{key}"), Problem::Required));
            }
        }
        for (first, second) in ISSUER_PAIRS {
            match (issuer.contains_key(first), issuer.contains_key(second)) {
                (true, false) => found.push((format!("{prefix}.{second}"), Problem::Required)),
                (false, true) => found.push((format!("{prefix}.{first}"), Problem::Required)),
                _ => {}
            }
        }
        for (key, allowed) in ISSUER_ENUMERATIONS {
            enumerated(issuer, key, &format!("{prefix}.{key}"), allowed, found);
        }
    }
}

fn door(table: &Table, found: &mut Vec<Found>) {
    let Some(api) = api_door(table) else {
        return;
    };
    let tls = table_at(api, "tls");
    listen::findings(api, API, door_enabled(table), found);
    let transport = installation_transport(table);
    if transport == InstallationTransport::OneComputer {
        // The settings of the door refuse the whole section (API-2.2a).
        return;
    }
    let has_mode = tls.is_some_and(|tls| tls.contains_key("mode"));
    if door_enabled(table) && encrypts(table) && !has_mode {
        found.push(("doors.api.tls.mode".to_owned(), Problem::Required));
    }
    let Some(tls) = tls else {
        return;
    };
    tls_findings(tls, API, found);
}

/// Every problem of the keys of `tls`, the section `tls` of the door whose dotted key is `door`,
/// besides a mode that is absent.
pub fn tls_findings(tls: &Table, door: &str, found: &mut Vec<Found>) {
    enumerated(tls, "mode", &format!("{door}.tls.mode"), &TLS_MODES, found);
    if tls.get("mode").and_then(Value::as_str) == Some("direct") {
        for key in DIRECT_KEYS {
            if !tls.contains_key(key) {
                found.push((format!("{door}.tls.{key}"), Problem::Required));
            }
        }
    }
    if let Some(header) = tls.get("forwarded_for_header").and_then(Value::as_str)
        && ForwardedForHeader::new(header).is_err()
    {
        let key = format!("{door}.tls.forwarded_for_header");
        found.push((key, Problem::ValueNotAllowed));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn findings(text: &str) -> Vec<(String, Problem)> {
        let text = format!(
            "{}{text}{}{}{}",
            super::super::BUSINESS_TIME_ZONE,
            super::super::GENERAL_LIMITS,
            super::super::MERGUS_CATALOG,
            super::super::STARTUP_KEYS
        );
        form_findings(&text.parse().unwrap())
    }

    #[test]
    fn adm_2_9a_required_keys_of_0_2_0_are_reported() {
        assert_eq!(
            findings("[doors.api]\nenabled = true\n[[identity.issuers]]\nid = \"a\"\n"),
            vec![
                ("identity.resource".to_owned(), Problem::Required),
                ("identity.issuers[0].issuer".to_owned(), Problem::Required),
                (
                    "identity.issuers[0].max_scopes".to_owned(),
                    Problem::Required
                ),
                ("doors.api.listen".to_owned(), Problem::Required),
                ("doors.api.tls.mode".to_owned(), Problem::Required),
            ]
        );
        let development = "[identity]\nresource = \"r\"\ndev_issuer = true\n\
                           [doors.api]\nenabled = true\nlisten = \"127.0.0.1:8443\"\n";
        assert_eq!(findings(development), vec![]);
        assert_eq!(findings("[identity]\nresource = \"r\"\n"), vec![]);
    }

    #[test]
    fn adm_2_12_the_tables_of_later_versions_are_not_yet_available() {
        let identity = "[identity]\nresource = \"r\"\n";
        let later = |key: &str| (key.to_owned(), Problem::NotYetAvailable);
        for (tables, key) in [
            ("[jobs]\n", "jobs"),
            ("[jobs.pages]\nmax_page_rows = 5\n", "jobs"),
            ("[executors.clickhouse]\n", "executors.clickhouse"),
            (
                "[executors.clickhouse.sources.events]\nuser = \"u\"\n",
                "executors.clickhouse",
            ),
        ] {
            let text = format!("{identity}{tables}");
            assert_eq!(findings(&text), vec![later(key)], "{tables}");
        }
    }

    #[test]
    fn adm_2_9c_direct_tls_requires_its_certificate_and_private_key() {
        let door = "[identity]\nresource = \"r\"\n[doors.api]\nenabled = true\n\
                    listen = \"127.0.0.1:8443\"\n[doors.api.tls]\n";
        assert_eq!(
            findings(&format!("{door}mode = \"direct\"\n")),
            vec![
                ("doors.api.tls.certificate".to_owned(), Problem::Required),
                ("doors.api.tls.private_key".to_owned(), Problem::Required),
            ]
        );
        let complete = format!(
            "{door}mode = \"direct\"\ncertificate = \"/c.pem\"\nprivate_key = \"secret:k\"\n"
        );
        assert_eq!(findings(&complete), vec![]);
        assert_eq!(findings(&format!("{door}mode = \"upstream\"\n")), vec![]);
    }

    #[test]
    fn adm_2_9b_values_outside_their_enumeration_or_form_are_not_allowed() {
        let text = "environment = \"staging\"\n[identity]\nresource = \"r\"\n\
                    [[identity.issuers]]\nid = \"a\"\nissuer = \"i\"\nuser_type = \"robot\"\n\
                    lane = \"l\"\nadvertise = true\nmax_scopes = []\nsender_constraint = \"x\"\n\
                    [doors.api]\nenabled = true\nlisten = \"localhost\"\n\
                    [doors.api.tls]\nmode = \"plain\"\nforwarded_for_header = \"a b\"\n";
        assert_eq!(
            findings(text),
            vec![
                (
                    "environment".to_owned(),
                    Problem::ValueNotIn(ENVIRONMENTS.to_vec())
                ),
                (
                    "identity.issuers[0].user_type".to_owned(),
                    Problem::ValueNotIn(vec!["internal", "external", "machine"])
                ),
                (
                    "identity.issuers[0].lane".to_owned(),
                    Problem::ValueNotIn(limits::LANES.to_vec())
                ),
                (
                    "identity.issuers[0].sender_constraint".to_owned(),
                    Problem::ValueNotIn(vec!["none", "dpop"])
                ),
                ("doors.api.listen".to_owned(), Problem::ValueNotAllowed),
                (
                    "doors.api.tls.mode".to_owned(),
                    Problem::ValueNotIn(TLS_MODES.to_vec())
                ),
                (
                    "doors.api.tls.forwarded_for_header".to_owned(),
                    Problem::ValueNotAllowed
                ),
            ]
        );
    }
}
