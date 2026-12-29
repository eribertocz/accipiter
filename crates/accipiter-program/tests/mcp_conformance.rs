//! The check `mcp-conformance` (TST-3.3): the MCP door of a replica against the official
//! conformance suite at its pinned version and against a client built with an official SDK.
//!
//! `scripts/ci/install_mcp_tools.py` installs both, with Node, in `target/mcp-conformance/`, and
//! the program `check.mjs` there runs them. `just mcp-conformance` does all of it.

#![cfg(test)]

mod both_doors;
mod discover_support;
mod isolation_support;
mod lanes_support;
mod session_pin_support;

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};

use both_doors::fixture::DOORS;
use both_doors::{READER, User, replica_for};
use isolation_support::Clients;
use serde_json::json;

/// The program that runs the suite and the client, once installed.
const PROGRAM: &str = "../../target/mcp-conformance/check.mjs";

/// The program in progress, stopped when the test ends before it.
struct Checks(Child);

impl Drop for Checks {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "needs Node and the packages of `scripts/mcp_conformance`; run `just mcp-conformance`"]
fn tst_3_3_the_official_suite_and_a_client_of_an_official_sdk_accept_the_door() {
    let program = Path::new(env!("CARGO_MANIFEST_DIR")).join(PROGRAM);
    let mut command = Command::new("node");
    command
        .arg(program)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    let mut checks = Checks(command.spawn().unwrap());
    let mut written = BufReader::new(checks.0.stdout.take().unwrap());
    let mut port = String::new();
    written.read_line(&mut port).unwrap();
    let port = port.trim_end().strip_prefix("port ").unwrap();

    let clients = Clients {
        web_page: Some(port.parse().unwrap()),
        ..Clients::default()
    };
    // The suite sends more requests in a second than the lane of the agents takes in the tests.
    let replica = replica_for("mcp-conformance", Some(10_000), &DOORS, clients).unwrap();
    let user = User::new(&replica, "reader-1", &READER);
    let target = json!({
        "door": format!("http://{}/mcp", user.mcp),
        "token": user.mcp_token,
        "question": {"sql": "SELECT sample_id, big FROM doors_model.samples \
                             ORDER BY sample_id, big LIMIT 2"},
        "rows": [[1, 42], [2, "9223372036854775807"]],
        "refused": {"query": {"dimensions": ["SAMPLES.SAMPLE_ID"]}, "sql": "SELECT 1"},
        "code": "ACC_REC_QUERY_OR_SQL",
    });
    let mut asked = checks.0.stdin.take().unwrap();
    writeln!(asked, "{target}").unwrap();
    let mut outcomes = String::new();
    written.read_to_string(&mut outcomes).unwrap();
    assert!(checks.0.wait().unwrap().success(), "{outcomes}");
    assert_eq!(outcomes.lines().count(), 6, "{outcomes}");
}
