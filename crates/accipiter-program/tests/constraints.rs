//! The constraints of identity and of the API door in the report of `accipiter check` and
//! `accipiter serve` (ADM-2.9, ADM-2.11, ADM-2.12, IDN-2, IDN-12.3, IDN-12.4, API-2.2, API-2.6).

#[cfg(test)]
mod common;

use common::{
    BUSINESS_TIME_ZONE, GENERAL_LIMITS, MERGUS_CATALOG, SECRETS_DIRECTORY, STARTUP_TABLES, Scratch,
    messages_of, run_in, without_lines,
};

const INVALID: &str = "ACC_ADM_CONFIG_INVALID\n";

/// A valid configuration with two issuers and the API door in `upstream` mode.
const BASE: &str = r#"environment = "test"

[identity]
resource = "https://accipiter.test.example"

[[identity.issuers]]
id = "company"
issuer = "https://login.test.example/realms/internal"
user_type = "internal"
lane = "screen"
advertise = true
max_scopes = ["accipiter:query", "accipiter:admin"]

[[identity.issuers]]
id = "partners"
issuer = "https://login.test.example/realms/partners"
user_type = "external"
lane = "external"
advertise = false
max_scopes = ["accipiter:query"]

[doors.api]
enabled = true
listen = "127.0.0.1:8443"
allowed_origins = ["https://ceyx.test.example"]

[doors.api.tls]
mode = "upstream"
"#;

/// The output of `accipiter <command> --config <file>` for a file of `text`, the general limits,
/// the Mergus catalog and, unless `text` declares it, the secrets directory.
fn report(command: &str, name: &str, text: &str) -> (String, i32) {
    let scratch = Scratch::new(name);
    let secrets = if text.contains("[secrets]") {
        ""
    } else {
        SECRETS_DIRECTORY
    };
    scratch.write(
        "accipiter.toml",
        &format!(
            "{BUSINESS_TIME_ZONE}{text}{GENERAL_LIMITS}{MERGUS_CATALOG}{secrets}{STARTUP_TABLES}"
        ),
    );
    let result = run_in(scratch.path(), &[command, "--config", "accipiter.toml"]);
    (without_lines(&result.stdout), result.status)
}

fn check(name: &str, text: &str) -> String {
    report("check", name, text).0
}

fn line(key: &str, message: &str, rule: &str) -> String {
    format!("accipiter.toml: {key}: {message} ({rule})\n{INVALID}")
}

#[test]
fn adm_2_11_a_valid_configuration_of_identity_and_the_door_is_ok() {
    assert_eq!(check("base", BASE), "ok\n");
}

/// A replacement in [`BASE`] and the line it reports: key, message and rule.
type Case = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

const PARTNERS: &str = "max_scopes = [\"accipiter:query\"]\n\n[doors.api]";

const IDENTITY_CASES: [Case; 12] = [
    (
        "\"accipiter:admin\"",
        "\"accipiter:everything\"",
        "identity.issuers[0].max_scopes",
        "not a scope of the service",
        "IDN-6.1",
    ),
    (
        PARTNERS,
        "max_scopes = [\"accipiter:admin\"]\n\n[doors.api]",
        "identity.issuers[1].max_scopes",
        "scope not allowed for an external issuer",
        "IDN-2.6",
    ),
    (
        "realms/partners",
        "realms/internal",
        "identity.issuers[1].issuer",
        "issuer address declared twice",
        "IDN-2.7",
    ),
    (
        "id = \"partners\"",
        "id = \"company\"",
        "identity.issuers[1].id",
        "issuer identifier declared twice",
        "IDN-2.7",
    ),
    (
        PARTNERS,
        "max_scopes = []\n[identity.issuers.introspection]\nclient_id = \"a\"\n\
         endpoint = \"http://login.test.example/i\"\nclient_secret = \"secret:i\"\n\n\
         [secrets]\ndirectory = \"/run/secrets/accipiter\"\n\n[doors.api]",
        "identity.issuers[1].introspection.endpoint",
        "HTTPS required",
        "IDN-9.5",
    ),
    (
        PARTNERS,
        "max_scopes = []\nsender_constraint = \"mtls\"\n\n[doors.api]",
        "identity.issuers[1].sender_constraint",
        "not yet available",
        "ADM-2.12",
    ),
    (
        "https://login.test.example/realms/internal",
        "http://login.test.example/i",
        "identity.issuers[0].issuer",
        "HTTPS required",
        "IDN-2.4",
    ),
    (
        PARTNERS,
        "max_scopes = []\njwks_uri = \"http://keys.test.example\"\n\n[doors.api]",
        "identity.issuers[1].jwks_uri",
        "HTTPS required",
        "IDN-2.4",
    ),
    (
        "lane = \"screen\"\n",
        "lane = \"screen\"\nalgorithms = [\"HS256\"]\n",
        "identity.issuers[0].algorithms",
        "algorithm not allowed",
        "IDN-3.4",
    ),
    (
        "lane = \"screen\"\n",
        "lane = \"screen\"\nclock_tolerance_seconds = 301\n",
        "identity.issuers[0].clock_tolerance_seconds",
        "clock tolerance above 300 seconds",
        "IDN-3.8",
    ),
    (
        "id = \"company\"",
        "id = \"ccccccccccccccccccccccccccccccccc\"",
        "identity.issuers[0].id",
        "identifier longer than 32 characters",
        "IDN-7.6",
    ),
    (
        PARTNERS,
        "max_scopes = []\nmachine_clients = [\"m\"]\n\n[doors.api]",
        "identity.issuers[1].machine_clients",
        "machine clients not allowed for an external issuer",
        "IDN-8.3",
    ),
];

const DOOR_CASES: [Case; 8] = [
    (
        "\"https://ceyx.test.example\"",
        "\"https://*.test.example\"",
        "doors.api.allowed_origins[0]",
        "wildcard origin not allowed",
        "API-2.6",
    ),
    (
        "mode = \"upstream\"",
        "mode = \"direct\"\ncertificate = \"/etc/accipiter/tls/cert.pem\"",
        "doors.api.tls.private_key",
        "required",
        "ADM-2.9",
    ),
    (
        "https://accipiter.test.example",
        "http://accipiter.test.example",
        "identity.resource",
        "HTTPS required",
        "IDN-11.2",
    ),
    (
        "listen = \"127.0.0.1:8443\"\n",
        "",
        "doors.api.listen",
        "required",
        "ADM-2.9",
    ),
    (
        "listen = \"127.0.0.1:8443\"",
        "listen = \"localhost\"",
        "doors.api.listen",
        "value not allowed",
        "ADM-2.3",
    ),
    (
        "mode = \"upstream\"",
        "mode = \"plain\"",
        "doors.api.tls.mode",
        "value not allowed, expected one of: direct, upstream",
        "ADM-2.3",
    ),
    (
        "mode = \"upstream\"\n",
        "",
        "doors.api.tls.mode",
        "required",
        "ADM-2.9",
    ),
    (
        "environment = \"test\"",
        "environment = \"staging\"",
        "environment",
        "value not allowed, expected one of: development, production, test",
        "ADM-2.3",
    ),
];

fn assert_cases(prefix: &str, cases: &[Case]) {
    for (index, (from, to, key, message, rule)) in cases.iter().enumerate() {
        assert!(BASE.contains(from), "case {index}");
        let text = BASE.replacen(from, to, 1);
        let output = check(&format!("{prefix}-{index}"), &text);
        assert_eq!(output, line(key, message, rule), "case {index}");
    }
}

#[test]
fn adm_2_11_each_identity_constraint_is_one_problem_line() {
    assert_cases("identity", &IDENTITY_CASES);
}

#[test]
fn adm_2_11_each_door_constraint_is_one_problem_line() {
    assert_cases("door", &DOOR_CASES);
}

#[test]
fn idn_8_3_machine_claim_without_machine_claim_prefix_is_required_on_the_missing_key() {
    let marker = "lane = \"screen\"\nmachine_claim = \"preferred_username\"\n";
    let only_claim = BASE.replacen("lane = \"screen\"\n", marker, 1);
    assert_eq!(
        check("only-claim", &only_claim),
        line(
            "identity.issuers[0].machine_claim_prefix",
            "required",
            "ADM-2.9"
        )
    );
    let marker = "lane = \"screen\"\nmachine_claim_prefix = \"service-account-\"\n";
    let only_prefix = BASE.replacen("lane = \"screen\"\n", marker, 1);
    assert_eq!(
        check("only-prefix", &only_prefix),
        line("identity.issuers[0].machine_claim", "required", "ADM-2.9")
    );
    let marker = "lane = \"screen\"\nmachine_claim = \"preferred_username\"\n\
                  machine_claim_prefix = \"service-account-\"\n";
    let both = BASE.replacen("lane = \"screen\"\n", marker, 1);
    assert_eq!(check("both", &both), "ok\n");
}

#[test]
fn adm_2_11_development_mode_constraints_are_problem_lines() {
    let development = BASE.replacen("[identity]\n", "[identity]\ndev_issuer = true\n", 1);
    let production = development.replacen("environment = \"test\"\n", "", 1);
    assert_eq!(
        check("production", &production),
        line(
            "identity.dev_issuer",
            "development issuer not allowed in production",
            "IDN-12.3"
        )
    );
    let without_mode = development.replacen("mode = \"upstream\"\n", "", 1);
    assert_eq!(check("without-mode", &without_mode), "ok\n");
}

#[test]
fn idn_12_4_development_mode_listens_only_on_the_loopback_interface() {
    let development = BASE.replacen("[identity]\n", "[identity]\ndev_issuer = true\n", 1);
    let everywhere = development.replacen("127.0.0.1:8443", "0.0.0.0:8443", 1);
    assert_eq!(
        check("everywhere", &everywhere),
        line(
            "doors.api.listen",
            "development mode listens only on the local interface",
            "IDN-12.4"
        )
    );
    let loopback_v6 = development.replacen("127.0.0.1:8443", "[::1]:8443", 1);
    assert_eq!(check("loopback-v6", &loopback_v6), "ok\n");
}

#[test]
fn adm_2_9a_a_configuration_without_identity_reports_the_resource_as_required() {
    assert_eq!(
        check("no-identity", "environment = \"test\"\n"),
        line("identity.resource", "required", "ADM-2.9")
    );
}

#[test]
fn adm_2_9b_every_constraint_problem_is_reported_and_no_value_is_printed() {
    let text = BASE
        .replacen(
            "\"https://ceyx.test.example\"",
            "\"https://*.secret-origin.example\"",
            1,
        )
        .replacen("\"accipiter:admin\"", "\"secret-scope-value\"", 1);
    let output = check("several", &text);
    assert_eq!(
        output,
        "accipiter.toml: doors.api.allowed_origins[0]: wildcard origin not allowed (API-2.6)\n\
         accipiter.toml: identity.issuers[0].max_scopes: not a scope of the service (IDN-6.1)\n\
         ACC_ADM_CONFIG_INVALID\n"
    );
    assert!(!output.contains("secret"));
}

#[test]
fn adm_2_9b_a_problem_names_the_file_that_defines_its_key() {
    let scratch = Scratch::new("two-files");
    let (identity, door) = BASE.split_at(BASE.find("[doors.api]").unwrap());
    scratch.write(
        "identity.toml",
        &format!(
            "{BUSINESS_TIME_ZONE}{}{GENERAL_LIMITS}{MERGUS_CATALOG}{SECRETS_DIRECTORY}{STARTUP_TABLES}",
            identity.replace("environment = \"test\"\n", "")
        ),
    );
    scratch.write(
        "door.toml",
        &format!("environment = \"test\"\n{door}").replace("upstream", "direct"),
    );
    let result = run_in(
        scratch.path(),
        &[
            "check",
            "--config",
            "identity.toml",
            "--config",
            "door.toml",
        ],
    );
    assert_eq!(
        result.stdout,
        format!(
            "door.toml: doors.api.tls.certificate: required (ADM-2.9)\n\
             door.toml: doors.api.tls.private_key: required (ADM-2.9)\n{INVALID}"
        )
    );
}

/// [`BASE`] in direct mode, with `keys` after the mode.
fn direct(keys: &str) -> String {
    BASE.replacen(
        "mode = \"upstream\"",
        &format!("mode = \"direct\"\n{keys}"),
        1,
    )
}

#[test]
fn adm_2_9c_direct_mode_with_its_certificate_and_key_is_ok() {
    let text = direct(
        "certificate = \"/etc/accipiter/tls/cert.pem\"\nprivate_key = \"secret:accipiter_tls_key\"",
    );
    assert_eq!(check("direct", &text), "ok\n");
}

#[test]
fn adm_2_9c_direct_mode_without_its_certificate_and_key_reports_both_as_required() {
    assert_eq!(
        check("direct-missing", &direct("")),
        format!(
            "accipiter.toml: doors.api.tls.certificate: required (ADM-2.9)\n\
             accipiter.toml: doors.api.tls.private_key: required (ADM-2.9)\n{INVALID}"
        )
    );
}

#[test]
fn adm_2_9c_direct_mode_key_is_a_secret_reference() {
    let text = direct("certificate = \"/c.pem\"\nprivate_key = \"k.pem\"");
    assert_eq!(
        check("direct-plain-key", &text),
        line(
            "doors.api.tls.private_key",
            "secret reference required",
            "ADM-2.2"
        )
    );
}

#[test]
fn adm_2_9c_upstream_mode_reads_no_certificate_or_key() {
    let text = BASE.replacen(
        "mode = \"upstream\"",
        "mode = \"upstream\"\ncertificate = \"/missing/cert.pem\"\n\
         private_key = \"secret:missing\"",
        1,
    );
    assert_eq!(check("upstream-keys", &text), "ok\n");
}

#[test]
fn idn_2_4a_check_accepts_the_trust_bundle_and_does_not_read_it() {
    let text = BASE.replacen(
        "[identity]\n",
        "[identity]\ntls_trust_bundle = \"trust/missing-office-ca.pem\"\n",
        1,
    );
    assert_eq!(check("trust-bundle", &text), "ok\n");
}

#[test]
fn adm_2_12_serve_with_an_invalid_configuration_prints_the_report_and_listens_on_nothing() {
    let text = BASE.replacen("mode = \"upstream\"", "mode = \"plain\"", 1);
    let (output, status) = report("serve", "serve-invalid", &text);
    assert_eq!(
        messages_of(&output),
        line(
            "doors.api.tls.mode",
            "value not allowed, expected one of: direct, upstream",
            "ADM-2.3"
        )
    );
    assert_eq!(status, 1);
}

#[test]
fn idn_12_3_serve_does_not_start_with_the_development_issuer_in_production() {
    // Attack catalog, row 37.
    let text = BASE
        .replacen(
            "environment = \"test\"\n",
            "environment = \"production\"\n",
            1,
        )
        .replacen("[identity]\n", "[identity]\ndev_issuer = true\n", 1);
    let (output, status) = report("serve", "serve-production", &text);
    assert_eq!(
        messages_of(&output),
        line(
            "identity.dev_issuer",
            "development issuer not allowed in production",
            "IDN-12.3"
        )
    );
    assert_eq!(status, 1);
}

/// The partners issuer of [`BASE`] with `[identity.issuers.introspection]`, and `secrets`.
fn with_introspection(secrets: &str) -> String {
    BASE.replacen(
        PARTNERS,
        &format!(
            "max_scopes = []\n[identity.issuers.introspection]\nclient_id = \"accipiter\"\n\
             endpoint = \"https://login.test.example/realms/partners/introspect\"\n\
             client_secret = \"secret:partners_introspection\"\ncache_seconds = 30\n\n\
             {secrets}[doors.api]"
        ),
        1,
    )
}

#[test]
fn idn_9_5_introspection_is_accepted_with_the_secrets_directory() {
    let secrets = "[secrets]\ndirectory = \"/run/secrets/accipiter\"\n\n";
    assert_eq!(check("introspection", &with_introspection(secrets)), "ok\n");
}

#[test]
fn adm_2_9c_without_the_secrets_directory_it_is_required() {
    let scratch = Scratch::new("secrets-required");
    scratch.write(
        "accipiter.toml",
        &format!(
            "{BUSINESS_TIME_ZONE}{}{GENERAL_LIMITS}{MERGUS_CATALOG}{STARTUP_TABLES}",
            with_introspection("")
        ),
    );
    let result = run_in(scratch.path(), &["check", "--config", "accipiter.toml"]);
    assert_eq!(
        result.stdout,
        line("secrets.directory", "required", "ADM-2.9")
    );
}

#[test]
fn adm_2_9c_the_keys_of_a_mergus_catalog_in_a_bucket_are_required() {
    let scratch = Scratch::new("mergus-required");
    scratch.write(
        "accipiter.toml",
        &format!(
            "{BUSINESS_TIME_ZONE}{BASE}{GENERAL_LIMITS}{STARTUP_TABLES}\n[mergus]\nenvironment = \"prod\"\n"
        ),
    );
    let result = run_in(scratch.path(), &["check", "--config", "accipiter.toml"]);
    let expected = [
        "mergus.catalog_url",
        "mergus.credentials",
        "secrets.directory",
        "storage.s3.endpoint",
        "storage.s3.region",
    ]
    .map(|key| format!("accipiter.toml: {key}: required (ADM-2.9)\n"))
    .concat();
    assert_eq!(result.stdout, format!("{expected}{INVALID}"));
    assert_eq!(result.status, 1);
}

#[test]
fn idn_9_5_introspection_declares_its_endpoint_client_and_secret() {
    let text = BASE.replacen(
        PARTNERS,
        "max_scopes = []\n[identity.issuers.introspection]\ncache_seconds = 0\n\n[doors.api]",
        1,
    );
    let prefix = "accipiter.toml: identity.issuers[1].introspection";
    let expected = format!(
        "{prefix}.client_id: required (ADM-2.9)\n{prefix}.client_secret: required (ADM-2.9)\n\
         {prefix}.endpoint: required (ADM-2.9)\n{INVALID}"
    );
    assert_eq!(check("introspection-keys", &text), expected);
}

#[test]
fn ops_2_14a_row_23_without_the_owner_digest_key_the_configuration_is_invalid() {
    let scratch = Scratch::new("owner-digest-required");
    let complete = format!("{GENERAL_LIMITS}{MERGUS_CATALOG}{STARTUP_TABLES}");
    let without = complete.replace(
        "owner_digest_key = \"secret:accipiter_owner_digest_key\"\n",
        "",
    );
    assert_ne!(without, complete);
    scratch.write(
        "accipiter.toml",
        &format!("{BUSINESS_TIME_ZONE}[identity]\nresource = \"r\"\n{without}"),
    );
    let result = run_in(scratch.path(), &["check", "--config", "accipiter.toml"]);
    assert!(
        result
            .stdout
            .contains("accipiter.toml: storage.owner_digest_key: required"),
        "{}",
        result.stdout
    );
    assert_eq!(result.status, 1);
}
