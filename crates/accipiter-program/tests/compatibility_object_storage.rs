//! The compatibility gate of 0.4.0 (ADM-8.3, TST-2.14, RDM-3.1): a replica of 0.3.1, the
//! release binary of `v0.3.1`, and a replica of 0.4.0, the binary built from the branch, run at
//! once against the same real stores of TST-3.6, and each reads what the other writes.
//!
//! What 0.3.1 writes and 0.4.0 reads, and back: the receipts kept for `GET /v1/receipts/{id}`
//! (API-4.2), the receipt key history `receipt-keys/` (RCP-4.3), the model registry (ADM-3) and
//! the audit log. For the audit log the test checks what the two versions share: both chains
//! stay intact side by side in the durable place, every record of both follows the
//! `accipiter.audit_record` contract, and each query has its start and end records; and, from
//! 0.5.0, the verification of the whole log with the public seal keys of `seal-keys/` finds no
//! discrepancy across the upgrade (AUD-8.3a, AUD-6.5). The earlier version writes one record per object and this one a group per
//! object; both are read record by record, a single record as a group of one (AUD-6.5). The 0.3.1 replica answers `ACC_NOT_YET_AVAILABLE` to the session routes and
//! to a query with a ticket in `session`, which is expected (ADM-8.3).
//!
//! The previous version is 0.3.1, the release that shipped the 0.3 line: the release of
//! `v0.3.0` has no assets. What ADM-8.3 says of 0.3.0 holds for 0.3.1, of the same line.
//!
//! The binaries of 0.3.1 come from `scripts/ci/fetch_previous_release.py`, which the
//! `object-storage` job of CI runs: it downloads them from this repository's release, checks
//! them against the release's `SHA256SUMS` and names their directory in
//! `ACCIPITER_TEST_PREVIOUS_RELEASE`. Nothing of 0.3.1 is built from source or committed.
//! The test needs the server running, so it is ignored by `cargo test` and run by
//! `just object-storage`. Each run has its own catalog, environment and model versions, so runs
//! share nothing they read. The publication is built by hand from the Mergus example, with
//! live `duckdb` tables over data the test creates from the Menura conformance model (TST-3.5).
//!
//! The test installs the binary of the branch by copying it. A second test, which needs no
//! server and runs with `cargo test`, checks that such a copy runs at once while other threads
//! start processes (TST-1.1).

#![cfg(test)]

mod common;
mod compatibility;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use accipiter_ports::{SystemClock, SystemRandomness, generate_request_id};
use serde_json::{Value, json};

use compatibility::http::{QUESTION, path_segment, send, token};
use compatibility::inputs::Inputs;
use compatibility::replica::{
    CURRENT_RECEIPT_KEY, PREVIOUS_RECEIPT_KEY, Replica, Shared, write_secrets,
};
use compatibility::stores::{self, Chain, DURABLE_BUCKET};

/// The session settings under which Menura fills the data of a case (Menura CS-4.2).
const MENURA_SESSION: &str =
    "LOAD icu; SET TimeZone = 'America/La_Paz'; SET integer_division = true;";

/// How many times the question is asked, a second apart, before a replica counts as not using
/// a newly active model: the other replica reads the active model again every five seconds
/// (ADM-3.5).
const ACTIVATION_ATTEMPTS: u32 = 30;

/// How many threads start processes without pause while the binary is copied and run.
const STARTING_THREADS: usize = 8;

/// How many times the binary is copied and run at once.
const FRESH_COPIES: usize = 20;

/// One run of the test: its directory, its identifier and its shared stores.
struct Run {
    root: PathBuf,
    id: String,
    catalog_prefix: String,
    environment: String,
}

impl Run {
    /// A fresh run: the data of the conformance model in a `DuckDB` file, and the publication
    /// built from it in the catalog bucket.
    fn prepare(inputs: &Inputs) -> Self {
        let id = generate_request_id(&SystemClock::new(), &SystemRandomness::new())
            .unwrap()
            .to_string();
        let root = std::env::temp_dir().join(format!("accipiter-compatibility-{id}"));
        let run = Self {
            catalog_prefix: format!("runs/{id}/catalog"),
            environment: format!("run-{id}"),
            root,
            id,
        };
        let database = run.fill_database(&inputs.model);
        let example = std::fs::read(&inputs.manifest).unwrap();
        let manifest = stores::derived_manifest(&example, &database);
        let catalog = stores::bucket(&run.client_secrets(), stores::CATALOG_BUCKET);
        stores::publish(
            &catalog,
            &run.catalog_prefix,
            &run.environment,
            &manifest,
            &inputs.model,
        );
        run
    }

    /// The `DuckDB` file of the data of the conformance model.
    fn fill_database(&self, model: &Path) -> PathBuf {
        let data = self.root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let database = data.join("conformance.duckdb");
        let script = format!(
            "{MENURA_SESSION}\n{}",
            std::fs::read_to_string(model.join("data.sql")).unwrap()
        );
        accipiter_executor_duckdb::fixtures::create_database(&database, &[], &script).unwrap();
        database
    }

    /// The secrets directory of the test's own clients of the buckets.
    fn client_secrets(&self) -> PathBuf {
        let directory = self.root.join("client");
        std::fs::create_dir_all(&directory).unwrap();
        write_secrets(
            &directory,
            &[
                ("storage", &stores::store_credentials()),
                ("storage_seals", &stores::seals_credentials()),
            ],
        )
    }

    fn shared(&self) -> Shared<'_> {
        Shared {
            catalog_prefix: &self.catalog_prefix,
            environment: &self.environment,
        }
    }

    /// The 0.3.1 replica, from the binaries of the release.
    fn start_previous(&self, inputs: &Inputs) -> Replica {
        let directory = self.root.join("previous");
        std::fs::create_dir_all(&directory).unwrap();
        let program = inputs.previous_program();
        Replica::start(
            compatibility::replica::PREVIOUS,
            &program,
            directory,
            &self.shared(),
            PREVIOUS_RECEIPT_KEY,
        )
    }

    /// The 0.4.0 replica, from the binaries of the branch, installed side by side (OPS-1.1).
    fn start_current(&self, inputs: &Inputs) -> Replica {
        let directory = self.root.join("current");
        let bin = directory.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let suffix = std::env::consts::EXE_SUFFIX;
        let program = bin.join(format!("accipiter{suffix}"));
        common::copy_executable(Path::new(env!("CARGO_BIN_EXE_accipiter")), &program);
        common::copy_executable(
            &inputs.worker,
            &bin.join(format!("accipiter-worker{suffix}")),
        );
        Replica::start(
            "0.4.0",
            &program,
            directory,
            &self.shared(),
            CURRENT_RECEIPT_KEY,
        )
    }

    /// The model of the conformance case under a description of this run and of `which`, so
    /// that each run and each version registers a model version of its own (ADM-3.2).
    fn model(&self, inputs: &Inputs, which: &str) -> String {
        let model = std::fs::read_to_string(inputs.model.join("model.yaml")).unwrap();
        let description =
            "    description: Catalog state with a period without rows that is not listed\n";
        assert!(model.contains(description), "the model has its description");
        model.replacen(
            description,
            &format!(
                "    description: The {which} model of the run {}\n",
                self.id
            ),
            1,
        )
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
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

/// Asserts that the 0.3.1 replica answers `ACC_NOT_YET_AVAILABLE` to opening a session and to a
/// query with the ticket of a session that the 0.4.0 replica opened (ADM-8.3, RDM-4.1, REC-2.3).
fn assert_sessions_not_yet_available(previous: &Replica, current: &Replica) {
    let code = |answer: &compatibility::http::Answer| answer.json()["code"].clone();
    let opened = send(
        current.address,
        "POST",
        "/v1/sessions",
        Some(&token(current.address, &["accipiter:query"])),
        None,
    );
    assert_eq!(
        opened.status,
        200,
        "0.4.0 opens a session: {}",
        opened.text()
    );
    let ticket = opened.json()["ticket"].as_str().unwrap().to_owned();
    let scopes = ["accipiter:query", "accipiter:discover"];
    let query = token(previous.address, &scopes);
    let open = send(previous.address, "POST", "/v1/sessions", Some(&query), None);
    assert_eq!(
        code(&open),
        "ACC_NOT_YET_AVAILABLE",
        "opening on 0.3.1 answers {}",
        open.status
    );
    let mut question: Value = serde_json::from_str(QUESTION).unwrap();
    question["session"] = json!(ticket);
    let body = question.to_string();
    let asked = send(
        previous.address,
        "POST",
        "/v1/query",
        Some(&query),
        Some(&body),
    );
    assert_eq!(
        code(&asked),
        "ACC_NOT_YET_AVAILABLE",
        "the query answers {}",
        asked.status
    );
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
#[ignore = "needs the S3-compatible server of `just object-storage` and the v0.3.1 binaries"]
fn adm_8_3_tst_2_14_replicas_of_0_3_1_and_0_4_0_read_what_the_other_writes() {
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
    assert_sessions_not_yet_available(&previous, &current);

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
