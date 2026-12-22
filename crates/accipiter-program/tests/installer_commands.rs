//! The commands an installer runs (ADM-10): `--version`, `probe` and the exit status of every
//! command, as the real binary answers them.

#[cfg(test)]
mod common;

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::sync::mpsc;
use std::time::Duration;

use common::installation::{Installation, text_of};
use common::served::Served;
use common::{Run, Scratch, fixtures, run_in};

/// The wait after which a probe is taken as hung. It does not measure the 4 seconds of ADM-10.2,
/// which the unit tests of the probe prove without the load of the machine.
const HANG: Duration = Duration::from_secs(30);

/// `accipiter probe` of `installation` printed nothing; gives its status.
#[cfg(test)]
fn probe(installation: &Installation) -> i32 {
    let run = installation.run(&["probe", "--config", "accipiter.toml"]);
    assert_eq!((run.stdout.as_str(), run.stderr.as_str()), ("", ""));
    run.status
}

/// Listens where the door of `installation` would, and answers every connection with `answer`,
/// keeping it open.
///
/// The door is moved to a port that this listener holds from the start. The port `installation`
/// chose was tried and released, and a process that another test starts at that moment may keep it
/// in use until it runs its program.
#[cfg(test)]
fn answering(installation: &mut Installation, answer: &'static str) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port is free");
    let address = listener.local_addr().expect("it has an address");
    let port = |address: SocketAddr| format!("listen_port = {}\n", address.port());
    installation.change(&port(installation.address), &port(address));
    installation.address = address;
    std::thread::spawn(move || {
        let mut open = Vec::new();
        for stream in listener.incoming() {
            let mut stream = stream.expect("a connection is accepted");
            let _ = stream.read(&mut [0_u8; 1024]);
            let _ = stream.write_all(answer.as_bytes());
            open.push(stream);
        }
    });
}

#[test]
fn adm_10_1_the_version_is_one_line_and_needs_no_configuration() {
    let scratch = Scratch::new("version");
    let run = run_in(scratch.path(), &["--version"]);
    assert_eq!(
        run.stdout,
        format!("accipiter {}\n", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!((run.stderr.as_str(), run.status), ("", 0));
}

#[test]
fn adm_10_2_the_probe_of_a_ready_replica_succeeds_and_prints_nothing() {
    let installation = Installation::new("probe-ready");
    assert_eq!(probe(&installation), 1, "nothing listens yet");
    let served = Served::start(&installation);
    assert_eq!(probe(&installation), 0);
    served.stop();
    assert_eq!(probe(&installation), 1, "it is stopped");
}

#[test]
fn adm_10_2_the_probe_in_direct_mode_does_not_verify_the_certificate() {
    let mut installation = Installation::new("probe-direct");
    let certificate = installation.root().join("certificate.pem");
    std::fs::copy(fixtures().join("tls-certificate.pem"), &certificate)
        .expect("the certificate is copied");
    let key = std::fs::read_to_string(fixtures().join("tls-key.pem")).expect("the key is read");
    installation.write_secret("tls", &key);
    let tls = format!(
        "[doors.api.tls]\nmode = \"direct\"\ncertificate = \"{}\"\n\
         private_key = {{ file = \"{}\" }}\n",
        text_of(&certificate),
        text_of(&installation.secret_file("tls"))
    );
    installation.configuration.push_str(&tls);
    installation.configure();
    let served = Served::start(&installation);
    assert_eq!(probe(&installation), 0);
    served.stop();
}

#[test]
fn adm_10_2_the_probe_connects_to_the_loopback_address_of_an_unspecified_one() {
    let mut installation = Installation::new("probe-unspecified");
    answering(
        &mut installation,
        "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n",
    );
    installation.change("dev_issuer = true\n", "");
    installation.change("environment = \"development\"\n", "");
    installation.change("\"127.0.0.1\"", "\"0.0.0.0\"");
    let upstream = "[doors.api.tls]\nmode = \"upstream\"\n";
    installation.configuration.push_str(upstream);
    installation.configure();
    let run = installation.run(&["check", "--config", "accipiter.toml"]);
    assert_eq!(run.status, 0, "{}", run.stdout);
    assert_eq!(probe(&installation), 0);
}

#[test]
fn adm_10_2_the_probe_ends_by_itself_with_status_1_on_any_other_answer() {
    let unavailable = "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n";
    for (name, answer) in [
        ("probe-503", unavailable),
        ("probe-silent", ""),
        ("probe-half", "HTTP/1.1 200"),
        ("probe-other", "not HTTP\r\n\r\n"),
    ] {
        let mut installation = Installation::new(name);
        answering(&mut installation, answer);
        // The first run of a new file takes longer on some platforms: it is not of the probe.
        assert_eq!(installation.run(&["--version"]).status, 0);
        let (sender, ended) = mpsc::channel();
        std::thread::spawn(move || sender.send(probe(&installation)));
        assert_eq!(ended.recv_timeout(HANG), Ok(1), "{name}");
    }
}

#[test]
fn adm_10_2_the_probe_fails_without_a_valid_configuration_or_a_door() {
    let mut installation = Installation::new("probe-invalid");
    answering(
        &mut installation,
        "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n",
    );
    std::fs::remove_file(installation.secret_file("seal")).expect("the secret is removed");
    assert_eq!(probe(&installation), 0, "it reads no secret");
    installation.change("enabled = true", "enabled = false");
    assert_eq!(probe(&installation), 1, "the door is off");
    installation.change("enabled = false", "enabled = \"yes\"");
    assert_eq!(probe(&installation), 1, "the configuration is invalid");
}

/// The status and the output of `accipiter` with `arguments` in `installation`.
#[cfg(test)]
fn assert_status(installation: &Installation, arguments: &[&str], status: i32) -> Run {
    let run = installation.run(arguments);
    assert_eq!(run.status, status, "{arguments:?}: {}", run.stdout);
    run
}

#[test]
fn adm_10_10_adm_2_13_wrong_usage_exits_with_status_2_and_names_every_command() {
    let installation = Installation::new("usage");
    for (arguments, command) in [
        (&["--versions"][..], "accipiter"),
        (&["--version", "--config"], "accipiter"),
        (&["check", "--other"], "check"),
        (&["serve", "--other"], "serve"),
        (&["identity", "explain"], "identity explain"),
        (&["audit", "verify"], "audit verify"),
        (&["receipt", "other"], "receipt"),
        (&["receipt", "verify"], "receipt verify"),
        (&["admin", "other"], "admin"),
        (&["probe", "--other"], "probe"),
        (&["probe", "--config"], "probe"),
        (&["backup"], "backup"),
        (&["backup", "verify", "--source", "."], "backup verify"),
    ] {
        let run = assert_status(&installation, arguments, 2);
        assert_eq!(
            run.stdout,
            format!(
                "ACC_ADM_USAGE_INVALID: {command}\ncommands: serve, check, identity explain, \
                 audit verify, receipt verify, admin, probe, backup verify, --version\n"
            )
        );
    }
}

#[test]
fn adm_10_10_a_command_exits_with_status_0_on_success_and_1_on_a_problem() {
    let installation = Installation::new("statuses");
    installation.write_secret("token", "not.a.token\n");
    let missing = ["--config", "missing.toml"];
    assert_status(&installation, &["--version"], 0);
    assert_status(&installation, &["check", "--config", "accipiter.toml"], 0);
    assert_status(&installation, &["check", missing[0], missing[1]], 1);
    assert_status(&installation, &["serve", missing[0], missing[1]], 1);
    assert_status(&installation, &["probe", missing[0], missing[1]], 1);
    let explain = [
        "identity",
        "explain",
        "--config",
        "accipiter.toml",
        "--token-file",
        "files/token",
    ];
    assert_status(&installation, &explain, 1);
    let receipt = ["receipt", "verify", "--receipt", "missing"];
    let receipt = [&receipt[..], &["--keys", "missing"]].concat();
    assert_status(&installation, &receipt, 1);
    let backup = ["backup", "verify", "--config", "accipiter.toml"];
    let source = [&backup[..], &["--source", "missing"]].concat();
    assert_status(&installation, &source, 1);
}
