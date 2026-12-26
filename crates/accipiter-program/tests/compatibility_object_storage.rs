//! The coexistence of two consecutive versions (ADM-8.3, TST-2.14, RDM-3.1): a replica of 0.8.0,
//! the release binary of `v0.8.0`, and a replica of the binary built from the branch run at once
//! against the same real stores of TST-3.6, and each reads what the other writes.
//!
//! What each reads of the other: the receipts kept for `GET /v1/receipts/{id}` (API-4.2), whose
//! owner both write in the keyed form (OPS-2.14c); the receipt key history `receipt-keys/`
//! (RCP-4.3); the model registry (ADM-3); the sessions, by their tickets; and the audit log. For
//! the audit log the test checks that both chains stay intact side by side in the durable place,
//! that every record of both follows the `accipiter.audit_record` contract, that each query has
//! its start and end records, that each finds the records of the discover functions of the other,
//! and that the whole log verifies with each version and with the public seal keys of
//! `seal-keys/` (AUD-8.3a, AUD-6.5).
//!
//! Both have the same configuration, with the result cache and its shared tier on. A test of its own
//! follows an upgrade over that tier (CCH-1.2, CCH-3.2): 0.8.0 compiles with Menura 1.6.2 and the
//! branch with 1.7.0, so each finds the results of the other only when both write one plan. Each
//! obeys the marks of `cache-marks/` and the withdrawals (CCH-6, CCH-7.4) that the other writes.
//! 0.8.0 starts over what the branch wrote, takes its place when an operator goes back, and leaves
//! it as it was.
//!
//! The binaries of 0.8.0 are the ones of its release, checked against the sums that the release
//! publishes. `ACCIPITER_TEST_PREVIOUS_RELEASE` names their directory. Nothing of 0.8.0 is built
//! from source or committed.
//! The test needs the server running, so it is ignored by `cargo test` and run by
//! `just object-storage`. Each run has its own catalog, environment and model versions, so runs
//! share nothing they read. The publications are built by hand from the Mergus example, over
//! a `DuckLake` catalog that the test creates from the Menura conformance model (TST-3.5).
//! The active model is one for the whole storage, so the tests run one at a time.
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
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};

use compatibility::cached;
use compatibility::http::{QUESTION, path_segment, send, token};
use compatibility::inputs::Inputs;
use compatibility::lake::ORDERS;
#[cfg(unix)]
use compatibility::queued;
use compatibility::replica::Replica;
use compatibility::run::Run;
use compatibility::shared_state;
use compatibility::stores::{self, Chain, DURABLE_BUCKET};

/// How many times the question is asked, a second apart, before a replica counts as not using
/// a newly active model: the other replica reads the active model again every five seconds
/// (ADM-3.5).
const ACTIVATION_ATTEMPTS: u32 = 30;

/// How many threads start processes without pause while the binary is copied and run.
const STARTING_THREADS: usize = 8;

/// How many times the binary is copied and run at once.
const FRESH_COPIES: usize = 20;

/// The turn of a test over the shared storage: it has one active model (ADM-3.4).
fn turn() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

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

/// A query answered by a replica: its request identifier and its signed receipt.
struct Answered {
    request_id: String,
    receipt: String,
}

/// The payload or the header of the compact JWS `receipt`, by its position.
fn jws_part(receipt: &str, position: usize) -> Value {
    let part = receipt.split('.').nth(position).unwrap();
    serde_json::from_slice(&accipiter_contracts::base64::decode_url(part).unwrap()).unwrap()
}

/// Whether the receipt of `answered` says that the result came from the cache.
fn is_from_cache(answered: &Answered) -> bool {
    jws_part(&answered.receipt, 1)["cache"] == true
}

/// Whether `answer` is the `ACC_REC_NO_ACTIVE_MODEL` of a replica that read the registry before
/// the other replica activated a model, and keeps that reading until it reads the pointer again,
/// at most five seconds later (ADM-3.5).
fn is_no_active_model_yet(answer: &compatibility::http::Answer) -> bool {
    answer.status == 503 && answer.json()["code"] == "ACC_REC_NO_ACTIVE_MODEL"
}

/// Asks the question in `json` on `replica` until its receipt names the model `version`, which
/// the replica then uses; the total is 22 (REC-1.1). Until the replica reads the pointer again
/// (ADM-3.5), it may still answer with the model it read before, or with no active model.
fn query_with_model(replica: &Replica, version: &str) -> Answered {
    let query = token(replica.address, &["accipiter:query"]);
    for _ in 0..ACTIVATION_ATTEMPTS {
        let answer = send(
            replica.address,
            "POST",
            "/v1/query",
            Some(&query),
            Some(QUESTION),
        );
        if is_no_active_model_yet(&answer) {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        assert_eq!(answer.status, 200, "{}: {}", replica.name, answer.text());
        let document = answer.json();
        let total = &document["rows"][0][0];
        let total = total.as_i64().or_else(|| total.as_str()?.parse().ok());
        assert_eq!(total, Some(22), "{}", replica.name);
        let receipt = document["receipt"].as_str().unwrap().to_owned();
        if jws_part(&receipt, 1)["model"] == version {
            let request_id = answer.header("accipiter-request-id").unwrap().to_owned();
            return Answered {
                request_id,
                receipt,
            };
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    panic!("{} uses the model {version}", replica.name);
}

/// Asks the question in `arrow` on `replica`, whose receipt it keeps (API-4.2), and reads that
/// kept receipt back from `replica`; the receipt names the model `version`.
fn query_kept(replica: &Replica, version: &str) -> Answered {
    let query = token(replica.address, &["accipiter:query"]);
    let mut question: Value = serde_json::from_str(QUESTION).unwrap();
    question["result_format"] = json!("arrow");
    let body = question.to_string();
    let answer = send(
        replica.address,
        "POST",
        "/v1/query",
        Some(&query),
        Some(&body),
    );
    assert_eq!(answer.status, 200, "{}: {}", replica.name, answer.text());
    let request_id = answer.header("accipiter-request-id").unwrap().to_owned();
    let path = format!("/v1/receipts/{request_id}");
    let kept = send(replica.address, "GET", &path, Some(&query), None);
    assert_eq!(kept.status, 200, "{}: {}", replica.name, kept.text());
    let receipt = kept.text();
    assert_eq!(jws_part(&receipt, 1)["model"], version, "{}", replica.name);
    Answered {
        request_id,
        receipt,
    }
}

/// The receipt keys `replica` publishes (RCP-4.3), by `kid`.
fn published_keys(replica: &Replica) -> Vec<Value> {
    let answer = send(
        replica.address,
        "GET",
        "/.well-known/accipiter-receipt-keys",
        None,
        None,
    );
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json()["keys"].as_array().unwrap().clone()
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

/// Asserts that `reader` serves the receipt `writer` kept for `answered` (API-4.2), and that it
/// verifies with the key `writer` published, which `reader` publishes too, read from
/// `receipt-keys/` (RCP-4.3).
fn assert_receipt_read(reader: &Replica, writer: &Replica, answered: &Answered) {
    let query = token(reader.address, &["accipiter:query"]);
    let path = format!("/v1/receipts/{}", answered.request_id);
    let kept = send(reader.address, "GET", &path, Some(&query), None);
    assert_eq!(
        kept.status,
        200,
        "{} serves the receipt {} kept: {}",
        reader.name,
        writer.name,
        kept.text()
    );
    assert_eq!(kept.text(), answered.receipt);
    let kid = jws_part(&answered.receipt, 0)["kid"].clone();
    let of = |replica: &Replica| {
        published_keys(replica)
            .into_iter()
            .find(|key| key["kid"] == kid)
            .unwrap_or_else(|| panic!("{} publishes the key {kid}", replica.name))
    };
    let published = of(writer);
    assert!(verifies_with(&answered.receipt, &published));
    assert_eq!(of(reader)["x"], published["x"], "{}", reader.name);
}

/// The chains of the replicas that answered `previous` and `current`, in that order.
fn chains(
    durable: &accipiter_storage::s3::S3Bucket,
    answered: [&Answered; 2],
) -> [(String, Chain); 2] {
    answered.map(|answered| {
        let chain_id = stores::chain_naming(durable, &answered.request_id);
        let chain = stores::chain(durable, &chain_id);
        (chain_id, chain)
    })
}

/// Asserts that every object of `before` is still in `after`, byte for byte: no replica
/// overwrote or removed a record of the other.
fn assert_kept(before: &Chain, after: &Chain, chain_id: &str) {
    for (seq, bytes) in before {
        assert_eq!(after.get(seq), Some(bytes), "record {seq} of {chain_id}");
    }
}

/// Asserts what the two versions share of the audit log (ADM-8.3): both chains stay intact side
/// by side, every record follows the contract, and each query has its start and end records.
fn assert_audit_log(
    earlier: &[(String, Chain); 2],
    later: &[(String, Chain); 2],
    queries: &[(&Answered, usize)],
) {
    assert_ne!(
        later[0].0, later[1].0,
        "each replica writes a chain of its own"
    );
    for ((chain_id, before), (same_id, after)) in earlier.iter().zip(later) {
        assert_eq!(chain_id, same_id);
        assert_kept(before, after, chain_id);
        stores::assert_records_follow_the_contract(chain_id, after);
    }
    for (answered, replica) in queries {
        let phases = stores::request_phases(&later[*replica].1, &answered.request_id);
        assert_eq!(
            phases,
            ["start", "end"],
            "the records of {}",
            answered.request_id
        );
    }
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

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage` and the v0.8.0 binaries"]
fn adm_8_3_tst_2_14_a_replica_of_0_8_0_and_one_of_the_branch_read_what_the_other_writes() {
    let _turn = turn();
    let Some(inputs) = Inputs::find() else {
        return;
    };
    let run = Run::prepare(&inputs);
    let durable = stores::bucket(&run.client_secrets(), DURABLE_BUCKET);
    let previous = run.start_previous(&inputs);
    let current = run.start_current(&inputs);

    let first = register_and_activate(&previous, &run.model(&inputs, "first"));
    let used_by_previous = query_with_model(&previous, &first);
    let by_previous = query_kept(&previous, &first);
    assert_receipt_read(&current, &previous, &by_previous);
    let read_by_current = query_with_model(&current, &first);
    let earlier = chains(&durable, [&by_previous, &read_by_current]);

    let second = register_and_activate(&current, &run.model(&inputs, "second"));
    assert_ne!(first, second, "each version registers a model of its own");
    let used_by_current = query_with_model(&current, &second);
    let by_current = query_kept(&current, &second);
    assert_receipt_read(&previous, &current, &by_current);
    let read_by_previous = query_with_model(&previous, &second);
    shared_state::assert_sessions_shared(&previous, &current);
    shared_state::assert_discover_records_read(&previous, &current);

    let later = chains(&durable, [&by_previous, &by_current]);
    let queries = [
        (&used_by_previous, 0),
        (&by_previous, 0),
        (&read_by_previous, 0),
        (&read_by_current, 1),
        (&used_by_current, 1),
        (&by_current, 1),
    ];
    assert_audit_log(&earlier, &later, &queries);
    let verification = stores::verify_audit(&run.client_secrets(), &run.root);
    assert_eq!(
        verification.discrepancy, None,
        "the chains verify across the upgrade"
    );
}

#[test]
#[ignore = "needs the S3-compatible server of `just object-storage` and the v0.8.0 binaries"]
fn adm_8_3_tst_2_14_0_8_0_and_the_branch_share_the_cache_and_each_gives_its_own_answers() {
    let _turn = turn();
    let Some(inputs) = Inputs::find() else {
        return;
    };
    let run = Run::prepare(&inputs);
    let [first, second, third] = &run.lake.publications;
    let previous = run.start_previous(&inputs);
    let current = run.start_current(&inputs);
    let model = register_and_activate(&previous, &run.model(&inputs, "cached"));

    // The two compilers write one plan for the question: the branch finds the result of 0.8.0.
    assert!(!is_from_cache(&query_with_model(&previous, &model)));
    run.wait_for_shared(1);
    assert!(is_from_cache(&query_with_model(&current, &model)));
    // They write two for the other: each executes its own, and then finds only its own.
    let (rows, cached) = cached::ask_other_plan(&previous);
    assert!(!rows.is_empty() && !cached);
    run.wait_for_shared(2);
    assert_eq!(cached::ask_other_plan(&current), (rows.clone(), false));
    run.wait_for_shared(3);
    for replica in [&previous, &current] {
        assert_eq!(cached::ask_other_plan(replica), (rows.clone(), true));
    }
    let kept = query_kept(&current, &model);

    // A purge by the branch, which 0.8.0 obeys; then a publication that the branch reads first.
    let mark = cached::purge(&current, ORDERS);
    assert_eq!(cached::ask(&current), (first.total, false));
    cached::wait_for_mark(&previous, mark);
    assert_eq!(cached::ask(&previous).0, first.total);
    let before = run.shared_results();
    run.publish(&inputs, second);
    cached::ask_until(&current, second.total);
    run.wait_for_shared(before + 1);
    assert!(cached::ask_until(&previous, second.total));
    // That publication is withdrawn.
    run.withdraw(&inputs, second, third);
    for replica in [&previous, &current] {
        cached::ask_until(replica, third.total);
    }

    // 0.8.0 starts again over all of it, and reads what the branch wrote.
    previous.stop();
    let previous = run.start_previous(&inputs);
    assert_eq!(cached::ask(&previous), (third.total, true));
    assert_receipt_read(&previous, &current, &kept);
    shared_state::assert_cache_records_found(&previous, mark, second.id);
    shared_state::assert_audit_log_intact(&[&previous, &current]);

    // Going back: 0.8.0 in the place of the branch.
    current.stop();
    let back = run.go_back(&inputs);
    assert_eq!(cached::ask(&back), (third.total, true));
    shared_state::assert_audit_log_intact(&[&back]);
    back.stop();
    previous.stop();

    // The upgrade again: what the cache wrote is still there.
    let current = run.start_current(&inputs);
    assert_eq!(cached::last_mark(&current), mark);
    assert_eq!(cached::ask(&current), (third.total, true));
}

// Covers: behavior/admin/operations.md#6
#[cfg(unix)]
#[test]
#[ignore = "needs the S3-compatible server of `just object-storage` and the v0.8.0 binaries"]
fn adm_8_3_0_8_0_reads_and_cancels_a_request_that_waits_in_a_queue_of_the_branch() {
    let _turn = turn();
    let Some(inputs) = Inputs::find() else {
        return;
    };
    let run = Run::prepare(&inputs);
    let durable = stores::bucket(&run.client_secrets(), DURABLE_BUCKET);
    let previous = run.start_previous(&inputs);
    let current = run.start_current_with(&inputs, queued::PATIENT_LANE);
    let model = register_and_activate(&current, &run.model(&inputs, "queued"));
    query_with_model(&current, &model);
    let earlier = queued::requests(&durable);
    let stored = |waits| queued::stored_one(&durable, &earlier, waits);

    let workers = queued::StoppedWorkers::of(&current);
    std::thread::scope(|scope| {
        let first = scope.spawn(|| queued::ask(&current, "holds_the_process"));
        queued::until("a request runs", || stored(false));
        let second = scope.spawn(|| queued::ask(&current, "waits"));
        let id = queued::until("a request is stored as one that waits", || stored(true));

        assert_eq!(queued::status_of(&previous, &id), "running");
        assert_eq!(queued::status_of(&current, &id), "queued");
        queued::cancel(&previous, &id);
        let answer = second.join().unwrap().text();
        assert!(answer.contains("ACC_REC_CANCELLED"), "{answer}");
        for replica in [&previous, &current] {
            // The end is stored after the answer.
            queued::until("the request is cancelled", || {
                (queued::status_of(replica, &id) == "cancelled").then_some(())
            });
        }
        drop(workers);
        assert_eq!(first.join().unwrap().status, 200);
    });

    current.stop();
    previous.stop();
    let verified = queued::previous_backup_verify(&run, &inputs);
    assert!(verified.ends_with("intact\n"), "{verified}");
}
