//! The life of `accipiter serve` as the program that supervises it sees it: the lines it writes
//! (ADM-10.4), its stop with a real signal, its exit status and the audit log it leaves
//! (ADM-10.3), and the files it writes (ADM-10.11).

#[cfg(test)]
mod common;

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use common::installation::{Installation, RECEIPT_PEM, RECEIPT_SEED, SESSION_SEED};
use common::served::{Ended, Served, Stopwatch, answer};
use common::{lines, messages_of};
use serde_json::Value;

/// A request for a development token whose body, of 19 bytes, is sent apart.
const HEADERS: &str = "POST /dev/token HTTP/1.1\r\nHost: a\r\nContent-Type: application/json\r\n\
                       Content-Length: 19\r\nConnection: close\r\n\r\n";
const BODY: &str = "{\"subject\":\"alice\"}";

/// The files under `directory`, recursively, in order of their paths.
#[cfg(test)]
fn files(directory: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(directory)
        .expect("the directory is listed")
        .map(|entry| entry.expect("the entry is read").path())
        .collect();
    entries.sort();
    entries
        .into_iter()
        .flat_map(|path| {
            if path.is_dir() {
                files(&path)
            } else {
                vec![path]
            }
        })
        .collect()
}

#[cfg(test)]
fn json_of(path: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(path).expect("the file is read")).expect("it is JSON")
}

/// The messages of the lines of `stream`, in order.
#[cfg(test)]
fn messages(stream: &str) -> Vec<String> {
    messages_of(stream).lines().map(str::to_owned).collect()
}

/// The chain of `installation` ends with its final record, and its last seal covers it
/// (AUD-6.4).
#[cfg(test)]
fn assert_closed(installation: &Installation) {
    let records: Vec<Value> = files(&installation.root().join("durable").join("audit"))
        .iter()
        .flat_map(|path| json_of(path).as_array().expect("a group is a list").clone())
        .collect();
    let last = records.last().expect("the chain has records");
    assert_eq!(last["asked"]["action"], "shutdown");
    let seals = files(&installation.root().join("seals").join("seals"));
    let seal = json_of(seals.last().expect("a seal is stored"));
    let covered = seal["chains"].as_array().expect("a seal covers chains");
    assert!(
        covered
            .iter()
            .any(|chain| chain["seq"] == last["seq"] && chain["hash"] == last["hash"]),
        "{seal}"
    );
}

/// `ended` wrote the three steps of its life and exited with status 0, within 30 seconds.
#[cfg(test)]
fn assert_stopped(ended: &Ended) {
    assert_eq!(messages(&ended.stdout), ["started", "stopping", "stopped"]);
    assert_eq!(ended.status, Some(0), "{}", ended.stderr);
    assert!(ended.took < Duration::from_secs(30), "{:?}", ended.took);
}

#[test]
fn adm_10_3_a_stop_answers_the_request_in_progress_then_seals_the_closed_chain() {
    let installation = Installation::new("stop-answered");
    let served = Served::start(&installation);
    let idle = served.send("GET /healthz HTTP/1.1\r\nHost: a\r\n\r\n");
    let mut request = served.send(HEADERS);
    std::thread::sleep(Duration::from_millis(300));
    let signaled = served.signal();
    served.wait_for("stopping");
    std::thread::sleep(Duration::from_secs(1));
    assert!(served.refuses(), "a new connection is refused");
    request
        .write_all(BODY.as_bytes())
        .expect("the body is sent");
    let answered = answer(request);
    assert!(answered.starts_with("HTTP/1.1 200"), "{answered}");
    assert!(answered.contains("access_token"), "it is answered whole");
    assert!(answer(idle).starts_with("HTTP/1.1 200"));
    let ended = served.ended(&signaled);
    assert_stopped(&ended);
    assert!(ended.took < Duration::from_secs(15), "{:?}", ended.took);
    assert_closed(&installation);
}

#[test]
fn adm_10_3_a_request_that_never_ends_is_cancelled_and_a_second_signal_changes_nothing() {
    let installation = Installation::new("stop-cancelled");
    let served = Served::start(&installation);
    let request = served.send(HEADERS);
    std::thread::sleep(Duration::from_millis(300));
    let before = Stopwatch::start();
    let signaled = served.signal();
    served.wait_for("stopping");
    served.signal();
    let ended = served.ended(&signaled);
    let whole = before.elapsed();
    assert_eq!(answer(request), "", "it is closed without an answer");
    assert_stopped(&ended);
    assert!(whole >= Duration::from_secs(20), "{whole:?}");
    assert_closed(&installation);
}

#[test]
fn adm_10_4_every_line_of_both_streams_is_a_json_object() {
    let installation = Installation::new("json-lines");
    let served = Served::start(&installation);
    let refused = served.exchange(
        "GET /v1/admin/status HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer not.a.token\r\n\
         Connection: close\r\n\r\n",
    );
    assert!(refused.starts_with("HTTP/1.1 401"), "{refused}");
    let ended = served.stop();
    assert_stopped(&ended);
    let errors = lines(&ended.stderr);
    assert_eq!(errors[0]["level"], "warn");
    assert_eq!(
        errors[0]["message"],
        "WARNING: development mode: the test issuer accepts tokens from POST /dev/token; never \
         use it in production"
    );
    assert!(errors.len() > 1, "the refused token has its line");
    assert!(!ended.stderr.contains("not.a.token"));
}

#[test]
fn adm_10_4_an_invalid_configuration_is_reported_in_json_lines_only() {
    let mut installation = Installation::new("json-report");
    installation.change("retention_days = 1825", "retention_dais = 1825");
    let result = installation.run(&["serve", "--config", "accipiter.toml"]);
    assert_eq!(result.status, 1);
    assert_eq!(result.stderr, "");
    let report = installation.run(&["check", "--config", "accipiter.toml"]);
    let expected: Vec<&str> = report.stdout.lines().collect();
    assert_eq!(messages(&result.stdout), expected);
    assert!(expected.len() > 1);
    let errors = lines(&result.stdout);
    assert!(errors.iter().all(|line| line["level"] == "error"));
}

#[test]
fn adm_10_4_a_start_that_fails_is_one_json_line() {
    let installation = Installation::new("json-failure");
    let holder = std::net::TcpListener::bind(installation.address).expect("the port is taken");
    let result = installation.run(&["serve", "--config", "accipiter.toml"]);
    drop(holder);
    assert_eq!(result.status, 1);
    assert_eq!(
        messages(&result.stdout),
        ["ACC_INTERNAL: cannot listen on doors.api.listen"]
    );
    assert_eq!(lines(&result.stderr).len(), 1, "{}", result.stderr);
}

#[test]
fn adm_10_11_serve_writes_only_in_its_places_with_its_directory_read_only() {
    let installation = Installation::new("read-only");
    let program = installation.program().parent().expect("it has a directory");
    let places = ["durable", "seals", "work", "local", "streams"];
    let outside = || -> Vec<PathBuf> {
        files(installation.root())
            .into_iter()
            .filter(|path| {
                !places
                    .iter()
                    .any(|place| path.starts_with(installation.root().join(place)))
            })
            .collect()
    };
    let before = outside();
    read_only(program, true);
    let served = Served::start_in(&installation, program);
    let health = "GET /healthz HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n";
    assert!(served.exchange(health).starts_with("HTTP/1.1 200"));
    assert_stopped(&served.stop());
    read_only(program, false);
    assert_eq!(outside(), before);
}

/// Makes `directory` read-only, or writable again so that the test can remove it.
#[cfg(unix)]
fn read_only(directory: &Path, only: bool) {
    common::restrict(directory, if only { 0o500 } else { 0o700 });
}

/// On Windows the attribute of a directory does not stop a write; the test then compares the
/// files alone.
#[cfg(windows)]
fn read_only(_directory: &Path, _only: bool) {}

#[test]
fn adm_10_6_ops_4_3a_a_seed_and_a_pem_of_the_same_key_are_one_key_for_two_uses() {
    let installation = Installation::new("key-reused");
    installation.write_secret("receipt", RECEIPT_PEM);
    installation.write_secret("session", RECEIPT_SEED);
    let run = installation.run(&["serve", "--config", "accipiter.toml"]);
    assert_eq!(run.status, 1);
    let written = messages_of(&run.stdout);
    assert!(written.starts_with("ACC_OPS_KEY_REUSED"), "{written}");
    assert!(!(run.stdout + &run.stderr).contains(RECEIPT_SEED));
    installation.write_secret("session", SESSION_SEED);
    assert_stopped(&Served::start(&installation).stop());
}
