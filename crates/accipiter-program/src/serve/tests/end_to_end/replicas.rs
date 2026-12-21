//! OPS-1.3 over local places: two replicas over the same stores serve any request. A local place
//! serves one replica at a time (OPS-2.9), so the replicas take turns: the first runs in a child
//! process of this test binary, serves a question, and is killed; its lock ends with it, and the
//! second, in this process, starts on the same directories and serves the receipt of that
//! question and a question of its own (test cases 11 and 12 of the storage, through `serve`).
//! The same turns show OPS-1.2: once the first is killed and the local temporary disk emptied,
//! the second answers the status of its request, delivers its receipt and accepts the session
//! ticket it signed.

use std::io::{BufRead as _, BufReader};
use std::process::{Child, Command, Stdio};

use super::*;

/// The variable that tells [`replica_in_a_child_process`] the directory of the shared places.
const SHARED_ROOT: &str = "ACCIPITER_TEST_SHARED_PLACES";

/// The line the child prints once it serves, followed by its address.
const LISTENING: &str = "replica listening on ";

#[test]
fn ops_1_3_two_replicas_over_the_same_stores_serve_any_request() {
    let Some((configuration, publications, worker)) = serving("two-replicas") else {
        return;
    };
    let root = configuration
        .secrets_directory
        .as_ref()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let (mut child, address) = first_replica(&root);
    let token = token(address, "analyst-1");
    let (status, headers, _) = post(
        address,
        "/v1/query",
        Some(&token),
        &QUESTION.replace("FORMAT", "arrow"),
    );
    assert!(status.ends_with("200 OK"), "{status}");
    let request_id = header(&headers, "accipiter-request-id").unwrap().to_owned();
    child.kill().unwrap();
    child.wait().unwrap();
    let second = Replica::start(configuration, publications, worker);
    // Each replica in development mode has its own test issuer key (IDN-12.5): the same user
    // takes a token of the other replica.
    let token = self::token(second.address, "analyst-1");
    let (status, _, receipt) = exchange(
        second.address,
        &format!(
            "GET /v1/receipts/{request_id} HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer {token}\r\n\
             Connection: close\r\n\r\n"
        ),
    );
    assert!(
        status.ends_with("200 OK"),
        "the other replica gives the receipt: {status}"
    );
    assert!(verifies(&String::from_utf8(receipt).unwrap()));
    let (status, _, body) = post(
        second.address,
        "/v1/query",
        Some(&token),
        &QUESTION.replace("FORMAT", "json"),
    );
    assert!(status.ends_with("200 OK"), "{status}");
    let document: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(total(&document), 22);
    second.stop();
    assert_eq!(audit_records(&root.join("durable"), &request_id).len(), 2);
}

#[test]
fn ops_1_2_another_replica_answers_for_what_a_killed_replica_recorded() {
    let Some((configuration, publications, worker)) = serving("killed-replica") else {
        return;
    };
    let root = configuration
        .secrets_directory
        .as_ref()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let (request_id, ticket) = killed_after_a_query_and_a_session(&root);
    let local_temp = &configuration.startup.storage.local_temporary.path;
    let _ = std::fs::remove_dir_all(local_temp);
    std::fs::create_dir_all(local_temp).unwrap();
    let second = Replica::start(configuration, publications, worker);
    let token = self::token(second.address, "analyst-1");
    for path in [
        format!("/v1/requests/{request_id}"),
        format!("/v1/receipts/{request_id}"),
    ] {
        let (status, _, _) = exchange(
            second.address,
            &format!(
                "GET {path} HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer {token}\r\n\
                 Connection: close\r\n\r\n"
            ),
        );
        assert!(status.ends_with("200 OK"), "{path}: {status}");
    }
    // These tests have no Mergus catalog, so what any session pinned reads as gone (SES-7.4):
    // the ticket the killed replica signed passes every check of SES-2.4 and reaches its pin,
    // while a ticket it did not sign is refused as invalid.
    let current = |ticket: &str| {
        let (_, _, body) = exchange(
            second.address,
            &format!(
                "GET /v1/sessions/current HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer {token}\r\n\
                 Accipiter-Session: {ticket}\r\nConnection: close\r\n\r\n"
            ),
        );
        let document: Value = serde_json::from_slice(&body).unwrap();
        document["code"].as_str().unwrap_or_default().to_owned()
    };
    assert_eq!(current(&ticket), "ACC_SES_PINNED_STATE_GONE");
    let (signed, _) = ticket.rsplit_once('.').unwrap();
    let forged = format!("{signed}.c2lnbmF0dXJl");
    assert_eq!(current(&forged), "ACC_SES_TICKET_INVALID");
    second.stop();
}

/// Starts the first replica over the places under `root`, asks it a question in `arrow` and
/// opens a session, then kills it: the identifier of the request and the ticket of the session.
fn killed_after_a_query_and_a_session(root: &Path) -> (String, String) {
    let (mut child, address) = first_replica(root);
    let token = token(address, "analyst-1");
    let (status, headers, _) = post(
        address,
        "/v1/query",
        Some(&token),
        &QUESTION.replace("FORMAT", "arrow"),
    );
    assert!(status.ends_with("200 OK"), "{status}");
    let request_id = header(&headers, "accipiter-request-id").unwrap().to_owned();
    let (status, _, opened) = post(address, "/v1/sessions", Some(&token), "{}");
    assert!(status.ends_with("200 OK"), "{status}");
    let opened: Value = serde_json::from_slice(&opened).unwrap();
    let ticket = opened["ticket"].as_str().unwrap().to_owned();
    child.kill().unwrap();
    child.wait().unwrap();
    (request_id, ticket)
}

/// Starts [`replica_in_a_child_process`] in a child process of this test binary, over the places
/// under `root`, and waits for its address.
fn first_replica(root: &Path) -> (Child, SocketAddr) {
    let module = module_path!()
        .split_once("::")
        .map_or(module_path!(), |(_, path)| path);
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("{module}::replica_in_a_child_process"),
            "--ignored",
            "--nocapture",
        ])
        .env(SHARED_ROOT, root)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    let address = output
        .lines()
        .map_while(Result::ok)
        .find_map(|line| line.strip_prefix(LISTENING).map(str::to_owned))
        .expect("the child replica serves");
    (child, address.parse().unwrap())
}

/// The first replica of [`ops_1_3_two_replicas_over_the_same_stores_serve_any_request`]: it
/// serves over the places under `ACCIPITER_TEST_SHARED_PLACES` until it is killed. Run only as
/// that child process, so it is ignored, and without the variable it returns at once.
#[test]
#[ignore = "the child process of ops_1_3_two_replicas_over_the_same_stores_serve_any_request"]
fn replica_in_a_child_process() {
    let Some(root) = std::env::var_os(SHARED_ROOT) else {
        return;
    };
    let Some((mut configuration, publications, worker)) = serving("child-replica") else {
        return;
    };
    configuration.startup.storage = super::super::local_storage(Path::new(&root));
    let replica = Replica::start(configuration, publications, worker);
    println!("{LISTENING}{}", replica.address);
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}
