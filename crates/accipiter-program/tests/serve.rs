//! `accipiter serve` from the command line: the warning of development mode on standard error
//! and the line of a door that cannot listen (IDN-12.4, API-2.2).

#[cfg(test)]
mod common;

use std::net::TcpListener;

use common::{GENERAL_LIMITS, MERGUS_CATALOG, Run, SECRETS_DIRECTORY, Scratch, run_in};

const WARNING: &str = "WARNING: development mode: the test issuer accepts tokens from POST /dev/token; never use it in production\n";

const CANNOT_LISTEN: &str = "ACC_INTERNAL: cannot listen on doors.api.listen\n";

/// Runs `accipiter serve` on a port another listener holds, so that it stops at once.
#[cfg(test)]
fn serve_on_a_taken_port(name: &str, identity: &str, tls: &str) -> Run {
    let taken = TcpListener::bind("127.0.0.1:0").expect("a local port is bound");
    let address = taken.local_addr().expect("the port is known");
    let configuration = format!(
        "environment = \"development\"\n[identity]\nresource = \"https://a.test.example\"\n\
         {identity}[doors.api]\nenabled = true\nlisten = \"{address}\"\n{tls}"
    );
    let scratch = Scratch::new(name);
    scratch.write(
        "accipiter.toml",
        &format!("{configuration}{GENERAL_LIMITS}{MERGUS_CATALOG}{SECRETS_DIRECTORY}"),
    );
    scratch.write_secrets();
    run_in(scratch.path(), &["serve", "--config", "accipiter.toml"])
}

#[test]
fn idn_12_4_every_start_in_development_mode_writes_the_warning_on_standard_error() {
    let result = serve_on_a_taken_port("warning", "dev_issuer = true\n", "");
    assert_eq!(result.stderr, WARNING);
    assert_eq!(result.stdout, CANNOT_LISTEN);
    assert_eq!(result.status, 1);
}

#[test]
fn idn_12_4_outside_development_mode_no_warning_is_written() {
    let upstream = "[doors.api.tls]\nmode = \"upstream\"\n";
    let result = serve_on_a_taken_port("no-warning", "", upstream);
    assert_eq!(result.stderr, "");
    assert_eq!(result.stdout, CANNOT_LISTEN);
    assert_eq!(result.status, 1);
}
