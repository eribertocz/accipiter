//! `accipiter serve` from the command line: the worker binary it needs (OPS-1.1), the warning of
//! development mode on standard error (IDN-12.4), and the line of a store it cannot reach
//! (OPS-2.1).

#[cfg(test)]
mod common;

use std::net::TcpListener;

use common::{
    BUSINESS_TIME_ZONE, GENERAL_LIMITS, MERGUS_CATALOG, Run, SECRETS_DIRECTORY, STARTUP_TABLES,
    Scratch, installed, run_program,
};

const WARNING: &str = "WARNING: development mode: the test issuer accepts tokens from POST /dev/token; never use it in production\n";

/// The line of a durable place that cannot be reached: the S3 endpoint of the tests refuses
/// connections.
const STORAGE_UNAVAILABLE: &str =
    "ACC_OPS_STORAGE_UNAVAILABLE: Storage is unavailable. Try again later.\n";

const WORKER_MISSING: &str = "ACC_INTERNAL: the accipiter-worker binary is missing\n";

/// Runs `accipiter serve`, installed with or without its worker binary, on a port another
/// listener holds; its store cannot be reached, so it stops before the door.
#[cfg(test)]
fn serve_installed(name: &str, identity: &str, tls: &str, with_worker: bool) -> Run {
    let taken = TcpListener::bind("127.0.0.1:0").expect("a local port is bound");
    let address = taken.local_addr().expect("the port is known");
    let configuration = format!(
        "environment = \"development\"\n[identity]\nresource = \"https://a.test.example\"\n\
         {identity}[doors.api]\nenabled = true\nlisten = \"{address}\"\n{tls}"
    );
    let scratch = Scratch::new(name);
    scratch.write(
        "accipiter.toml",
        &format!(
            "{BUSINESS_TIME_ZONE}{configuration}{GENERAL_LIMITS}{MERGUS_CATALOG}{SECRETS_DIRECTORY}{STARTUP_TABLES}"
        ),
    );
    scratch.write_secrets();
    let program = installed(scratch.path(), with_worker);
    run_program(
        &program,
        scratch.path(),
        &["serve", "--config", "accipiter.toml"],
        &[],
    )
}

#[test]
fn ops_1_1_serve_refuses_to_start_without_the_worker_binary_beside_it() {
    let result = serve_installed("no-worker", "dev_issuer = true\n", "", false);
    assert_eq!(result.stdout, WORKER_MISSING);
    assert_eq!(result.stderr, "");
    assert_eq!(result.status, 1);
}

#[test]
fn idn_12_4_every_start_in_development_mode_writes_the_warning_on_standard_error() {
    let result = serve_installed("warning", "dev_issuer = true\n", "", true);
    assert_eq!(result.stderr, WARNING);
    assert_eq!(result.stdout, STORAGE_UNAVAILABLE);
    assert_eq!(result.status, 1);
}

#[test]
fn idn_12_4_outside_development_mode_no_warning_is_written() {
    let upstream = "[doors.api.tls]\nmode = \"upstream\"\n";
    let result = serve_installed("no-warning", "", upstream, true);
    assert_eq!(result.stderr, "");
    assert_eq!(result.stdout, STORAGE_UNAVAILABLE);
    assert_eq!(result.status, 1);
}
