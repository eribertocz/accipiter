//! `accipiter identity explain` from the command line: its configuration, its token file and a
//! token it rejects before any key is needed (IDN-13.3, IDN-13.4).

#[cfg(test)]
mod common;

use common::{
    BUSINESS_TIME_ZONE, GENERAL_LIMITS, MERGUS_CATALOG, SECRETS_DIRECTORY, STARTUP_TABLES, Scratch,
    run_in,
};

const CONFIGURATION: &str = "environment = \"test\"\n[identity]\n\
                             resource = \"https://accipiter.test.example\"\n";

/// A token of an issuer that is not declared: `{"alg":"EdDSA"}`, `{"iss":"https://x.example"}`.
const UNKNOWN_ISSUER: &str =
    "eyJhbGciOiJFZERTQSJ9.eyJpc3MiOiJodHRwczovL3guZXhhbXBsZSJ9.c2lnbmF0dXJl";

fn explain(name: &str, configuration: &str, token: Option<&str>) -> (String, String, i32) {
    let scratch = Scratch::new(name);
    scratch.write(
        "accipiter.toml",
        &format!(
            "{BUSINESS_TIME_ZONE}{configuration}{GENERAL_LIMITS}{MERGUS_CATALOG}{SECRETS_DIRECTORY}{STARTUP_TABLES}"
        ),
    );
    if let Some(token) = token {
        scratch.write("token", &format!("{token}\n"));
    }
    let arguments = [
        "identity",
        "explain",
        "--config",
        "accipiter.toml",
        "--token-file",
        "token",
    ];
    let result = run_in(scratch.path(), &arguments);
    (result.stdout, result.stderr, result.status)
}

#[test]
fn idn_13_4_a_token_of_an_unknown_issuer_fails_the_issuer_check() {
    let (stdout, stderr, status) = explain("unknown", CONFIGURATION, Some(UNKNOWN_ISSUER));
    assert_eq!(
        stdout,
        "ok size\nok format\nFAIL issuer ACC_IDN_ISSUER_UNKNOWN\n"
    );
    assert_eq!(status, 1);
    for part in UNKNOWN_ISSUER.split('.') {
        assert!(!stdout.contains(part) && !stderr.contains(part));
    }
}

#[test]
fn idn_13_4_a_token_file_that_cannot_be_read_is_reported() {
    let (stdout, _, status) = explain("no-token", CONFIGURATION, None);
    assert_eq!(stdout, "token file cannot be read\n");
    assert_eq!(status, 1);
}

#[test]
fn idn_13_4_an_invalid_configuration_prints_its_report() {
    let (stdout, _, status) = explain("invalid", "environment = \"test\"\n", Some("a.b.c"));
    assert_eq!(
        stdout,
        "accipiter.toml: identity.resource: required (ADM-2.9)\nACC_ADM_CONFIG_INVALID\n"
    );
    assert_eq!(status, 1);
}
