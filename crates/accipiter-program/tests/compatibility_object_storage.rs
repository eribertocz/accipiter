//! The upgrade from the previous version (ADM-8.3, TST-2.14): the release binary of `v0.10.0` writes
//! queries with their audit log, kept receipts, receipt keys and an active model in the real
//! stores of TST-3.6, and stops; only then the binary built from the branch starts over the same
//! places, and reads all of it.
//!
//! The binaries of 0.10.0 are the ones of its release, checked against the sums that the release
//! publishes. `ACCIPITER_TEST_PREVIOUS_RELEASE` names their directory. Nothing of 0.10.0 is built
//! from source or committed.
//! The test needs the server running, so it is ignored by `cargo test` and run by
//! `just object-storage`. Each run has its own catalog, environment and model version, so runs
//! share nothing they read but the active model, which each run registers. The publication is built
//! by hand from the Mergus example, over a `DuckLake` catalog that the test creates from the Menura
//! conformance model (TST-3.5).
//!
//! The test installs the binary of the branch by copying it. A second test, which needs no
//! server and runs with `cargo test`, checks that such a copy runs at once while other threads
//! start processes (TST-1.1).

#![cfg(test)]

mod common;
mod compatibility;

use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

use compatibility::audit;
use compatibility::http::{Answer, QUESTION, USER, path_segment, send, token, token_of};
use compatibility::inputs::Inputs;
use compatibility::replica::Replica;
use compatibility::run::Run;
use compatibility::stores::{self, DURABLE_BUCKET};

/// How many threads start processes without pause while the binary is copied and run.
const STARTING_THREADS: usize = 8;

/// How many times the binary is copied and run at once.
const FRESH_COPIES: usize = 20;

/// Registers `model` on `replica` and activates it (ADM-3.1, ADM-3.4); returns its version.
fn register_and_activate(replica: &Replica, model: &str) -> String {
    let admin = token(replica.address, &["accipiter:admin"]);
    let body = json!({ "model": model }).to_string();
    let registered = send(
        replica.address,
        "POST",
        "/v1/admin/models",
        Some(&admin),
        Some(&body),
    );
    assert!(
        (200..300).contains(&registered.status),
        "{} registers: {} {}",
        replica.name,
        registered.status,
        registered.text()
    );
    let version = registered.json()["version"].as_str().unwrap().to_owned();
    let path = format!("/v1/admin/models/{}/activate", path_segment(&version));
    let activated = send(replica.address, "POST", &path, Some(&admin), None);
    assert_eq!(activated.status, 200, "{}", activated.text());
    assert_eq!(activated.json()["status"], "active");
    version
}

/// The payload or the header of the compact JWS `receipt`, by its position.
fn jws_part(receipt: &str, position: usize) -> Value {
    let part = receipt.split('.').nth(position).unwrap();
    serde_json::from_slice(&accipiter_contracts::base64::decode_url(part).unwrap()).unwrap()
}

/// The answer of `replica` to the question of the test in `format`, which is 200.
fn ask(replica: &Replica, format: &str) -> Answer {
    let mut question: Value = serde_json::from_str(QUESTION).unwrap();
    question["result_format"] = json!(format);
    let query = token(replica.address, &["accipiter:query"]);
    let answer = send(
        replica.address,
        "POST",
        "/v1/query",
        Some(&query),
        Some(&question.to_string()),
    );
    assert_eq!(answer.status, 200, "{}: {}", replica.name, answer.text());
    answer
}

/// Asserts that `replica` answers the question, whose total is 22 (REC-1.1), with the model
/// `version`, which its receipt names; returns the identifier of the request.
fn assert_answers_with(replica: &Replica, version: &str) -> String {
    let answer = ask(replica, "json");
    let document = answer.json();
    let total = &document["rows"][0][0];
    let total = total.as_i64().or_else(|| total.as_str()?.parse().ok());
    assert_eq!(total, Some(22), "{}", replica.name);
    let receipt = document["receipt"].as_str().unwrap();
    let model = &jws_part(receipt, 1)["model"];
    assert_eq!(model, version, "{}", replica.name);
    answer.header("accipiter-request-id").unwrap().to_owned()
}

/// A request whose receipt is kept (API-4.2).
struct Kept {
    request_id: String,
    receipt: String,
}

/// The answer of `replica` to `subject`, who asks for the receipt kept for `request_id`.
fn kept_receipt(replica: &Replica, subject: &str, request_id: &str) -> Answer {
    let user = token_of(replica.address, subject, &["accipiter:query"]);
    let path = format!("/v1/receipts/{request_id}");
    send(replica.address, "GET", &path, Some(&user), None)
}

/// Asks the question in `arrow` on `replica`, whose receipt it keeps, and reads that receipt.
fn query_kept(replica: &Replica) -> Kept {
    let answer = ask(replica, "arrow");
    let request_id = answer.header("accipiter-request-id").unwrap().to_owned();
    let kept = kept_receipt(replica, USER, &request_id);
    assert_eq!(kept.status, 200, "{}: {}", replica.name, kept.text());
    Kept {
        request_id,
        receipt: kept.text(),
    }
}

/// Asserts that `reader` serves the receipt `kept` to its owner, and to no other user.
fn assert_served_to_its_owner(reader: &Replica, kept: &Kept) {
    let owner = kept_receipt(reader, USER, &kept.request_id);
    assert_eq!(owner.status, 200, "{}: {}", reader.name, owner.text());
    assert_eq!(owner.text(), kept.receipt);
    let other = kept_receipt(reader, "analyst-2", &kept.request_id);
    assert_eq!(other.status, 404, "{}", other.text());
    assert_eq!(other.json()["code"], "ACC_RCP_NOT_FOUND");
}

/// The answer of `replica` to [`USER`], who posts `body` to `path`, which is 200.
fn posted(replica: &Replica, path: &str, body: &Value) -> Value {
    let user = token(replica.address, &["accipiter:query"]);
    let body = body.to_string();
    let answer = send(replica.address, "POST", path, Some(&user), Some(&body));
    assert_eq!(answer.status, 200, "{}: {}", replica.name, answer.text());
    answer.json()
}

/// Asserts what the branch says of `earlier`, a receipt the previous version kept with a
/// fingerprint of another algorithm: its signature is valid, and next to a new receipt of the same
/// question its result is neither the same nor another (RCP-3.4a).
fn assert_another_algorithm(current: &Replica, earlier: &Kept) {
    let verified = posted(
        current,
        "/v1/receipts/verify",
        &json!({"receipt": earlier.receipt}),
    );
    assert_eq!(verified["valid"], true, "{verified}");
    assert_eq!(verified["trustworthy"], true, "{verified}");
    let new = query_kept(current);
    for (kept, prefix) in [(earlier, "acc-fp1:"), (&new, "acc-fp2:")] {
        let payload = jws_part(&kept.receipt, 1);
        let fingerprint = payload["result"]["fingerprint"].as_str().unwrap();
        assert!(fingerprint.starts_with(prefix), "{fingerprint}");
    }
    let compared = posted(
        current,
        "/v1/receipts/compare",
        &json!({"first": earlier.request_id, "second": new.request_id}),
    );
    assert_eq!(compared["same_result"], Value::Null, "{compared}");
    assert_eq!(compared["differences"], json!([]), "{compared}");
}

/// The receipt key that `replica` publishes for the receipt `receipt` (RCP-4.3).
fn published_key(replica: &Replica, receipt: &str) -> Value {
    let path = "/.well-known/accipiter-receipt-keys";
    let answer = send(replica.address, "GET", path, None, None);
    assert_eq!(answer.status, 200, "{}", answer.text());
    let kid = &jws_part(receipt, 0)["kid"];
    let document = answer.json();
    let mut keys = document["keys"].as_array().unwrap().iter();
    let key = keys.find(|key| key["kid"] == *kid);
    key.unwrap_or_else(|| panic!("{} publishes the key {kid}", replica.name))
        .clone()
}

/// Whether the compact JWS `receipt` verifies with the Ed25519 key `jwk` (RCP-4.1).
fn verifies_with(receipt: &str, jwk: &Value) -> bool {
    use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
    let (input, signature) = receipt.rsplit_once('.').unwrap();
    let key = accipiter_contracts::base64::decode_url(jwk["x"].as_str().unwrap()).unwrap();
    let signature = accipiter_contracts::base64::decode_url(signature).unwrap();
    UnparsedPublicKey::new(&ED25519, key)
        .verify(input.as_bytes(), &signature)
        .is_ok()
}

/// Runs `program` without arguments and waits for it. Whether it starts and how it ends do not
/// matter: what matters is that this thread starts a process.
fn start_and_wait(program: &Path) {
    let _ = Command::new(program)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Copies `source` under `directory` with [`common::copy_executable`] `FRESH_COPIES` times, runs
/// each copy at once and returns the errors of the runs that could not start.
fn run_fresh_copies(source: &Path, directory: &Path) -> Vec<String> {
    let suffix = std::env::consts::EXE_SUFFIX;
    let mut errors = Vec::new();
    for copy in 0..FRESH_COPIES {
        let program = directory.join(format!("accipiter-{copy}{suffix}"));
        common::copy_executable(source, &program);
        if let Err(error) = Command::new(&program)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        {
            errors.push(format!("copy {copy}: {error}"));
        }
        std::fs::remove_file(&program).unwrap();
    }
    errors
}

/// Sets its flag when dropped, so that the threads that start processes stop even when the
/// copies panic.
struct StopOnDrop<'a>(&'a AtomicBool);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Issue 234: with `std::fs::copy`, a process another thread forks while the copy is open
/// inherits its write descriptor, and the first run of the copy can fail with "Text file busy".
#[test]
fn tst_1_1_a_freshly_copied_binary_runs_at_once_while_other_threads_start_processes() {
    let scratch = common::Scratch::new("fresh-copies");
    let source = Path::new(env!("CARGO_BIN_EXE_accipiter"));
    let stop = AtomicBool::new(false);
    let errors = std::thread::scope(|scope| {
        for _ in 0..STARTING_THREADS {
            scope.spawn(|| {
                while !stop.load(Ordering::Relaxed) {
                    start_and_wait(source);
                }
            });
        }
        let _stop_on_return = StopOnDrop(&stop);
        run_fresh_copies(source, scratch.path())
    });
    assert!(errors.is_empty(), "every copy runs at once: {errors:?}");
}

// Covers: behavior/admin/operations.md#4a
// Covers: behavior/receipt/result-fingerprint.md#9
#[test]
#[ignore = "needs the S3-compatible server of `just object-storage` and the v0.10.0 binaries"]
fn adm_8_3_tst_2_14_the_branch_reads_all_that_the_previous_version_wrote_before_it_stopped() {
    let Some(inputs) = Inputs::find() else {
        return;
    };
    let run = Run::prepare(&inputs);
    let durable = stores::bucket(&run.client_secrets(), DURABLE_BUCKET);

    let previous = run.start_previous(&inputs);
    let model = register_and_activate(&previous, &run.model(&inputs));
    let asked = assert_answers_with(&previous, &model);
    let kept = query_kept(&previous);
    let key = published_key(&previous, &kept.receipt);
    assert!(verifies_with(&kept.receipt, &key));
    previous.stop();
    let chain_id = stores::chain_naming(&durable, &kept.request_id);
    let written = stores::chain(&durable, &chain_id);
    stores::assert_records_follow_the_contract(&chain_id, &written);

    let current = run.start_current(&inputs);
    assert_answers_with(&current, &model);
    assert_served_to_its_owner(&current, &kept);
    let read = published_key(&current, &kept.receipt);
    assert_eq!(read["x"], key["x"]);
    assert!(verifies_with(&kept.receipt, &read));
    assert_another_algorithm(&current, &kept);
    audit::assert_requests_found(&current, &[&asked, &kept.request_id]);
    audit::assert_audit_log_intact(&current);
    current.stop();
    assert_eq!(
        stores::chain(&durable, &chain_id),
        written,
        "the branch leaves the chain of the previous version as it was"
    );
}
