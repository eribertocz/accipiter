//! `telemetry.otlp_endpoint` from the command line: an HTTPS address, or an HTTP one in
//! development mode only (OPS-5.1).

#[cfg(test)]
mod common;

use common::{
    BUSINESS_TIME_ZONE, GENERAL_LIMITS, MERGUS_CATALOG, SECRETS_DIRECTORY, STARTUP_TABLES, Scratch,
    messages_of, run_in, without_lines,
};

const BASE: &str = "environment = \"test\"\n[identity]\nresource = \"https://a.test.example\"\n\
                    [doors.api]\nenabled = true\nlisten = \"127.0.0.1:0\"\n\
                    [doors.api.tls]\nmode = \"upstream\"\n";

const DEVELOPMENT: &str = "environment = \"development\"\n[identity]\n\
                           resource = \"https://a.test.example\"\ndev_issuer = true\n\
                           [doors.api]\nenabled = true\nlisten = \"127.0.0.1:0\"\n";

/// Runs `accipiter <command>` on `configuration` with the endpoint `endpoint`.
#[cfg(test)]
fn run_with_endpoint(
    name: &str,
    command: &str,
    configuration: &str,
    endpoint: &str,
) -> common::Run {
    let scratch = Scratch::new(name);
    let text = format!(
        "{BUSINESS_TIME_ZONE}{configuration}[telemetry]\notlp_endpoint = \"{endpoint}\"\n\
         {GENERAL_LIMITS}{MERGUS_CATALOG}{SECRETS_DIRECTORY}{STARTUP_TABLES}"
    );
    scratch.write("accipiter.toml", &text);
    run_in(scratch.path(), &[command, "--config", "accipiter.toml"])
}

#[test]
fn ops_5_1_an_https_endpoint_is_valid() {
    let result = run_with_endpoint("https", "check", BASE, "https://otel.test.example:4318");
    assert_eq!(result.stdout, "ok\n");
    assert_eq!(result.status, 0);
}

#[test]
fn ops_5_1_an_http_endpoint_outside_development_mode_is_a_configuration_problem() {
    let expected = "accipiter.toml: telemetry.otlp_endpoint: HTTPS required (OPS-5.1)\n\
                    ACC_ADM_CONFIG_INVALID\n";
    for command in ["check", "serve"] {
        let result = run_with_endpoint(command, command, BASE, "http://127.0.0.1:4318");
        let report = match command {
            "serve" => messages_of(&result.stdout),
            _ => result.stdout,
        };
        assert_eq!(without_lines(&report), expected, "{command}");
        assert_eq!(result.stderr, "", "{command}");
        assert_eq!(result.status, 1, "{command}");
    }
}

#[test]
fn ops_5_1_an_http_endpoint_is_valid_in_development_mode() {
    let result = run_with_endpoint("development", "check", DEVELOPMENT, "http://127.0.0.1:4318");
    assert_eq!(result.stdout, "ok\n");
    assert_eq!(result.status, 0);
}
