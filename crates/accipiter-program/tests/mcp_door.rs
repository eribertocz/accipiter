//! The MCP door of an installed replica (MCP-1.5, MCP-2.1, MCP-2.2b, MCP-2.4a, MCP-2.4b): its
//! port, its configuration, its audience, its brake and its stop, beside the API door.

#![cfg(test)]

mod common;
mod mcp_door_support;

use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

use common::installation::{Installation, text_of};
use common::served::{Served, answer};
use common::{fixtures, messages_of, stored_files, without_lines};
use mcp_door_support::*;
use serde_json::{Value, json};

/// Whether nothing listens on `address`.
fn refuses(address: SocketAddr) -> bool {
    TcpStream::connect_timeout(&address, Duration::from_secs(2)).is_err()
}

/// The door and the code of each record that `installation` keeps with a code.
fn rejections(installation: &Installation) -> Vec<(String, String)> {
    stored_files(&installation.root().join("durable").join("audit"))
        .into_iter()
        .filter_map(|(_, bytes)| serde_json::from_slice::<Value>(&bytes).ok())
        .filter_map(|group| group.as_array().cloned())
        .flatten()
        .filter_map(|record| {
            let code = record["outcome"]["code"].as_str()?.to_owned();
            Some((record["door"].as_str()?.to_owned(), code))
        })
        .collect()
}

/// What `accipiter check` writes of `installation`.
fn checked(installation: &Installation) -> String {
    let run = installation.run(&["check", "--config", "accipiter.toml"]);
    without_lines(&run.stdout)
}

// Covers: doors/mcp.md#22
#[test]
fn mcp_1_5_a_door_turned_off_does_not_listen() {
    let (installation, mcp, resource) = with_mcp("mcp-off", false);
    let served = Served::start(&installation);
    assert!(refuses(mcp));
    let (status, _) = development_token(installation.address, Some(&resource));
    assert_eq!(status, 400, "nothing else knows its resource");
    drop(served);
}

// Covers: doors/mcp.md#26
#[test]
fn mcp_2_4b_a_token_for_one_door_never_opens_the_other() {
    let (installation, mcp, resource) = with_mcp("mcp-audience", true);
    let served = Served::start(&installation);
    let api = installation.address;
    let [for_api, by_default, for_mcp] =
        [Some(API), None, Some(resource.as_str())].map(|resource| token(api, resource));
    let (status, body) = parsed(&exchange(mcp, &discover(&for_mcp)));
    assert_eq!(
        (status, &body["result"]["resultType"]),
        (200, &json!("complete"))
    );
    for other in [&for_api, &by_default] {
        assert_eq!(parsed(&exchange(mcp, &discover(other))).0, 401);
        assert_ne!(parsed(&exchange(api, &capabilities(other))).0, 401);
    }
    assert_eq!(parsed(&exchange(api, &capabilities(&for_mcp))).0, 401);
    assert_eq!(
        development_token(api, Some("https://b.test.example")).0,
        400
    );
    served.stop();
    let mismatch = "ACC_IDN_AUDIENCE_MISMATCH";
    let recorded: Vec<_> = rejections(&installation)
        .into_iter()
        .filter(|(_, code)| code == mismatch)
        .collect();
    let of = |door: &str| recorded.iter().filter(|(at, _)| at == door).count();
    assert_eq!((of("mcp"), of("api")), (2, 1), "{recorded:?}");
}

// Covers: doors/mcp.md#27
#[test]
fn mcp_2_4a_the_metadata_names_the_door() {
    let (installation, mcp, resource) = with_mcp("mcp-metadata", true);
    let served = Served::start(&installation);
    let well_known = "/.well-known/oauth-protected-resource";
    for path in [format!("{well_known}/mcp"), well_known.to_owned()] {
        let get = format!("GET {path} HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n");
        let (status, document) = parsed(&exchange(mcp, &get));
        assert_eq!((status, &document["resource"]), (200, &json!(resource)));
    }
    drop(served);
}

// Covers: doors/mcp.md#37
#[test]
fn mcp_2_2b_the_failures_at_both_doors_add_up() {
    let (installation, mcp, resource) = with_mcp("mcp-brake", true);
    let served = Served::start(&installation);
    let api = installation.address;
    let valid = token(api, Some(&resource));
    for _ in 0..10 {
        assert_eq!(parsed(&exchange(api, &capabilities("not.a.token"))).0, 401);
        assert_eq!(parsed(&exchange(mcp, &discover("not.a.token"))).0, 401);
    }
    assert_eq!(parsed(&exchange(mcp, &discover(&valid))).0, 429);
    assert_eq!(parsed(&exchange(api, &capabilities(&valid))).0, 429);
    drop(served);
}

#[test]
fn adm_10_3_a_stop_answers_the_request_in_progress_of_the_mcp_door() {
    let (installation, mcp, resource) = with_mcp("mcp-stop", true);
    let served = Served::start(&installation);
    let request = discover(&token(installation.address, Some(&resource)));
    let (head, tail) = request.split_at(request.len() - 5);
    let mut stream = send(mcp, head);
    std::thread::sleep(Duration::from_millis(300));
    let signaled = served.signal();
    served.wait_for("stopping");
    std::thread::sleep(Duration::from_secs(1));
    assert!(refuses(mcp), "a new connection is refused");
    std::io::Write::write_all(&mut stream, tail.as_bytes()).expect("the rest is sent");
    let answered = answer(stream);
    assert!(answered.starts_with("HTTP/1.1 200"), "{answered}");
    let ended = served.ended(&signaled);
    assert_eq!(ended.status, Some(0), "{}", ended.stderr);
    assert!(ended.took < Duration::from_secs(15), "{:?}", ended.took);
}

#[test]
fn mcp_1_5_the_start_names_the_door_that_failed() {
    let (mut installation, mcp, _) = with_mcp("mcp-failures", true);
    let taken = TcpListener::bind(mcp).expect("the port is free");
    let failure = |installation: &Installation| {
        let run = installation.run(&["serve", "--config", "accipiter.toml"]);
        assert_eq!(run.status, 1);
        messages_of(&run.stdout)
    };
    let written = failure(&installation);
    let expected = "ACC_INTERNAL: cannot listen on doors.mcp.listen\n";
    assert!(written.ends_with(expected), "{written}");
    drop(taken);
    let key = std::fs::read_to_string(fixtures().join("tls-key.pem")).expect("it is read");
    installation.write_secret("tls", &key);
    installation.configuration = format!(
        "{}[doors.mcp.tls]\nmode = \"direct\"\ncertificate = \"{}/none.pem\"\n\
         private_key = \"{}\"\n",
        installation.configuration,
        text_of(&fixtures()),
        text_of(&installation.secret_file("tls")),
    );
    installation.configure();
    let written = failure(&installation);
    let expected = "ACC_INTERNAL: cannot use the TLS certificate of doors.mcp.tls\n";
    assert!(written.ends_with(expected), "{written}");
}

// Covers: doors/mcp.md#34
#[test]
fn mcp_2_4a_the_check_asks_for_a_resource_of_its_own() {
    let (mut installation, _, resource) = with_mcp("mcp-check", true);
    assert_eq!(checked(&installation), "ok\n");
    let line = format!("resource = \"{resource}\"\n");
    installation.change(&line, "");
    let required = "accipiter.toml: doors.mcp.resource: required (ADM-2.9)\n";
    assert!(checked(&installation).starts_with(required));
    installation.change(
        "[doors.mcp]\n",
        &format!("[doors.mcp]\nresource = \"{API}\"\n"),
    );
    let same = checked(&installation);
    let expected = "accipiter.toml: doors.mcp.resource: value not allowed (";
    assert!(same.starts_with(expected), "{same}");
}

#[test]
fn mcp_2_1_the_check_reads_the_private_key_of_the_door() {
    let (mut installation, ..) = with_mcp("mcp-key", true);
    installation.write_secret("tls", "not a private key\n");
    installation.configuration = format!(
        "{}[doors.mcp.tls]\nmode = \"direct\"\ncertificate = \"{}/tls-certificate.pem\"\n\
         private_key = \"{}\"\n",
        installation.configuration,
        text_of(&fixtures()),
        text_of(&installation.secret_file("tls")),
    );
    installation.configure();
    let written = checked(&installation);
    let expected = "accipiter.toml: doors.mcp.tls.private_key: ACC_OPS_SECRET_INVALID (OPS-4.1a)\n";
    assert!(written.starts_with(expected), "{written}");
}
