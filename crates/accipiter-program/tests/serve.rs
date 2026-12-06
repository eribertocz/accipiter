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

#[test]
fn ops_1_6_serve_contacts_no_server_outside_the_closed_list() {
    let store = TcpListener::bind("127.0.0.1:0").expect("a local port is bound");
    let proxy = TcpListener::bind("127.0.0.1:0").expect("a local port is bound");
    proxy
        .set_nonblocking(true)
        .expect("the listener is non-blocking");
    let store_address = store.local_addr().expect("the port is known");
    let contacted = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = std::sync::Arc::clone(&contacted);
    // The object store of the test closes every connection at once.
    std::thread::spawn(move || {
        for stream in store.incoming() {
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            drop(stream);
        }
    });
    let proxy_address = format!("http://{}", proxy.local_addr().expect("the port is known"));
    let taken = TcpListener::bind("127.0.0.1:0").expect("a local port is bound");
    let address = taken.local_addr().expect("the port is known");
    let configuration = format!(
        "{BUSINESS_TIME_ZONE}environment = \"development\"\n[identity]\n\
         resource = \"https://a.test.example\"\ndev_issuer = true\n[doors.api]\nenabled = true\n\
         listen = \"{address}\"\n{GENERAL_LIMITS}{MERGUS_CATALOG}{SECRETS_DIRECTORY}{STARTUP_TABLES}"
    )
    .replace("https://127.0.0.1:9", &format!("https://{store_address}"))
    .replace("region = \"us-east-1\"\n", "region = \"us-east-1\"\npath_style = true\n");
    let scratch = Scratch::new("closed-list");
    scratch.write("accipiter.toml", &configuration);
    scratch.write_secrets();
    let program = installed(scratch.path(), true);
    let proxies = [
        ("HTTPS_PROXY", proxy_address.as_str()),
        ("HTTP_PROXY", proxy_address.as_str()),
        ("ALL_PROXY", proxy_address.as_str()),
    ];
    let result = run_program(
        &program,
        scratch.path(),
        &["serve", "--config", "accipiter.toml"],
        &proxies,
    );
    assert_eq!(result.status, 1, "the store of the test does not answer");
    assert!(
        contacted.load(std::sync::atomic::Ordering::SeqCst) > 0,
        "the object store, on the closed list, is contacted: {}",
        result.stdout
    );
    assert!(
        matches!(proxy.accept(), Err(error) if error.kind() == std::io::ErrorKind::WouldBlock),
        "no other server is contacted"
    );
}
