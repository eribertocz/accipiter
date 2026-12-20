//! `accipiter serve` end to end, in process with the wiring the binary uses ([`start_serving`]):
//! local places, the Menura conformance model `cat-state-valid-001` registered and active, its
//! data read by the `DuckDB` worker processes, a development token, then `POST /v1/query` in
//! `json` and in `arrow` over HTTP, a receipt that verifies, and the start and end records in
//! the audit log (REC-1.1, API-3.1, API-4.1, API-4.2, RCP-3.5, OPS-1.2, OPS-1.3).
//!
//! The model, its catalog documents and its data are those of the Menura commit of TEC-3
//! (TST-3.5); nothing of them is copied here. Without them, or without the worker binary, each
//! test prints one skip line, or fails when `CI` is set.

use std::collections::BTreeSet;
use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use accipiter_contracts::Timestamp;
use accipiter_core::interfaces::{CatalogDocuments, ManifestId, PublicationState};
use accipiter_core::{IssuerId, Subject, SystemClock, UtcTimestamp};
use accipiter_ports::{Administrator, ModelRegistry, PersonalColumns, PublishedTable};
use accipiter_semantic::{DurableModelRegistry, SecondApprover};
use accipiter_session::{Publication, Publications};
use accipiter_storage::places::Places;
use accipiter_storage::secrets::SecretsDirectory;
use serde_json::Value;

use super::super::*;
use super::configuration;

/// The Menura commit of TEC-3.
const MENURA_COMMIT: &str = "7763df36b6a3a9cfbf6d225dedc7dae0ac7e211b";
/// The conformance model.
const MODEL: &str = "cat-state-valid-001";
/// The session settings under which Menura fills the data of a case (Menura CS-4.2).
const MENURA_SESSION: &str =
    "LOAD icu; SET TimeZone = 'America/La_Paz'; SET integer_division = true;";
const MANIFEST: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
/// The data source of the plans of the model.
const DATA_SOURCE: &str = "conformance:catalog";
/// A door in development mode, behind equipment that terminates TLS.
const DEVELOPMENT: &str = "environment = \"development\"\n[identity]\n\
                           resource = \"https://a.test.example\"\ndev_issuer = true\n\
                           [doors.api]\nenabled = true\nlisten = \"127.0.0.1:0\"\n";
/// The question of the tests: the total amount of the orders, 22.
const QUESTION: &str = r#"{"contract": "accipiter.request", "contract_version": "1.0.0",
    "query": {"metrics": [{"metric": "total_amount", "alias": "total_amount"}]},
    "reference_time": "2026-11-15T12:00:00-04:00", "result_format": "FORMAT"}"#;

/// Present only outside CI; in CI a missing input fails.
fn present(path: PathBuf, what: &str) -> Option<PathBuf> {
    if path.exists() {
        return Some(path);
    }
    assert!(std::env::var_os("CI").is_none(), "{what} is absent");
    println!("skip: {what} is absent");
    None
}

pub(super) fn conformance_model() -> Option<PathBuf> {
    let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/upstream/menura")
        .join(MENURA_COMMIT)
        .join("conformance/models")
        .join(MODEL);
    present(
        directory,
        "the Menura conformance model (run `just upstream`)",
    )
}

/// The worker binary, built with the workspace in the profile directory of this test.
pub(super) fn worker_binary() -> Option<PathBuf> {
    let name = format!("accipiter-worker{}", std::env::consts::EXE_SUFFIX);
    let test = std::env::current_exe().ok()?;
    let binary = test
        .ancestors()
        .map(|directory| directory.join(&name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| PathBuf::from(&name));
    present(binary, "the accipiter-worker binary (build the workspace)")
}

/// The adopted publication of the model: its catalog documents, and its two tables read live
/// from the `DuckDB` file `database`.
fn publications(model: &Path, database: &Path) -> Arc<Publications> {
    let table = |physical: &str| PublishedTable {
        name: physical.rsplit('.').next().unwrap_or(physical).to_owned(),
        physical: physical.to_owned(),
        engine: "duckdb".to_owned(),
        location: database.to_string_lossy().into_owned(),
        encrypted: false,
        pin_kind: "live".to_owned(),
        snapshot_id: None,
        data_token: None,
        live: true,
        catalog: None,
        data_as_of: None,
        fresh: None,
        health: "healthy".to_owned(),
    };
    let publication = Publication {
        manifest_id: ManifestId::new(MANIFEST).unwrap(),
        catalog: CatalogDocuments::new(
            std::fs::read(model.join("catalog-schema.json")).unwrap(),
            std::fs::read(model.join("catalog-state.json")).unwrap(),
        ),
        published_at: Timestamp::try_from("2026-11-28T06:00:00Z".to_owned()).unwrap(),
        readable_until: UtcTimestamp::from_unix_nanoseconds(i128::from(i64::MAX)),
        tables: vec![table("shop.orders"), table("shop.customers")],
        personal_columns: PersonalColumns::new(),
    };
    let publications = Publications::new();
    publications.adopt(publication, UtcTimestamp::from_unix_nanoseconds(0));
    Arc::new(publications)
}

/// Fills the `DuckDB` file of the model's data and registers and activates the model in the
/// durable place of `configuration` (ADM-3.1, ADM-3.4).
fn prepare(model: &Path, configuration: &Configuration, state: &PublicationState) -> PathBuf {
    let root = configuration
        .secrets_directory
        .as_ref()
        .unwrap()
        .parent()
        .unwrap();
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let database = data.join(format!("{MODEL}.duckdb"));
    let script = format!(
        "{MENURA_SESSION}\n{}",
        std::fs::read_to_string(model.join("data.sql")).unwrap()
    );
    accipiter_executor_duckdb::fixtures::create_database(&database, &[], &script).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let secrets =
            SecretsDirectory::open(configuration.secrets_directory.as_ref().unwrap()).unwrap();
        let clock = Arc::new(SystemClock::new());
        let places = Places::open(&configuration.startup.storage, &secrets, clock.clone())
            .await
            .unwrap();
        let registry =
            DurableModelRegistry::new(places.durable(), clock, SecondApprover::NotRequired);
        let administrator = Administrator::new(
            IssuerId::new("company".to_owned()).unwrap(),
            Subject::new("admin-1".to_owned()).unwrap(),
        );
        let content = std::fs::read(model.join("model.yaml")).unwrap();
        let registered = registry
            .register(content, None, state, &administrator)
            .await
            .unwrap();
        let version = registered.entry().version.clone();
        registry
            .activate(&version, state, &administrator)
            .await
            .unwrap();
    });
    database
}

/// How long a serve has to report its address.
const START_LIMIT: Duration = Duration::from_secs(60);

/// Held while a serve of these tests starts, so that one starts at a time.
///
/// A start launches one worker process to read the time zones and then each worker process of
/// the lane, one after another, and each process writes, hashes and loads its extension files
/// (EXD-3.5a). The test harness runs as many tests at once as the machine has processors, and
/// starts launched together gain nothing from it: on the four processors of the macOS x86-64
/// runner, one start alone took 6 seconds and each of four at once 22 to 25 seconds, more than a
/// third of [`START_LIMIT`], which a slower runner exceeded (issue 326). One at a time, each
/// start takes what it takes alone, whatever the number of tests, and the four take no longer
/// together. A start that panics leaves the lock poisoned; the next one takes it all the same,
/// so that only the test that failed fails.
static STARTING: Mutex<()> = Mutex::new(());

/// A serving replica: its address and the flag that stops it.
pub(super) struct Replica {
    pub(super) address: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

impl Replica {
    /// Starts `serve` with `configuration` over `publications`.
    pub(super) fn start(
        configuration: Configuration,
        publications: Arc<Publications>,
        worker: PathBuf,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let (sender, receiver) = mpsc::channel();
        let starting = STARTING.lock().unwrap_or_else(PoisonError::into_inner);
        let thread = std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async move {
                let (door, sealer) = start_serving(configuration, publications, None, worker)
                    .await
                    .unwrap();
                sender
                    .send(door.as_ref().unwrap().local_address().unwrap())
                    .unwrap();
                let _ = until_stopped(door, async move {
                    while !flag.load(Ordering::SeqCst) {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                    Ok(())
                })
                .await;
                let _ = sealer.shutdown().await;
            });
        });
        let address = receiver.recv_timeout(START_LIMIT).unwrap();
        drop(starting);
        Self {
            address,
            stop,
            thread,
        }
    }

    pub(super) fn stop(self) {
        self.stop.store(true, Ordering::SeqCst);
        self.thread.join().unwrap();
    }
}

/// One HTTP/1.1 exchange: the status line, the headers, lower-cased, and the body.
pub(super) fn exchange(address: SocketAddr, request: &str) -> (String, String, Vec<u8>) {
    let mut stream = TcpStream::connect(address).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .unwrap();
    let head = String::from_utf8(response[..split].to_vec()).unwrap();
    let (status, headers) = head.split_once("\r\n").unwrap();
    (
        status.to_owned(),
        headers.to_lowercase(),
        response[split + 4..].to_vec(),
    )
}

/// `POST path` with `body` and, if any, the bearer `token`.
pub(super) fn post(
    address: SocketAddr,
    path: &str,
    token: Option<&str>,
    body: &str,
) -> (String, String, Vec<u8>) {
    let authorization = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    exchange(
        address,
        &format!(
            "POST {path} HTTP/1.1\r\nHost: a\r\n{authorization}Content-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    )
}

/// A token of the test issuer for `subject` with the scope `accipiter:query` and the role
/// `analyst` of the model (IDN-12.7).
pub(super) fn token(address: SocketAddr, subject: &str) -> String {
    let body =
        format!(r#"{{"subject":"{subject}","scopes":["accipiter:query"],"roles":["analyst"]}}"#);
    let (status, _, document) = post(address, "/dev/token", None, &body);
    assert!(status.ends_with("200 OK"), "{status}");
    let document: Value = serde_json::from_slice(&document).unwrap();
    document["access_token"].as_str().unwrap().to_owned()
}

/// The value of the header `name` in `headers`.
pub(super) fn header<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
    headers
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{name}: ")))
}

/// The replica of the tests and its durable directory, or `None` when an input is absent.
pub(super) fn serving(name: &str) -> Option<(Configuration, Arc<Publications>, PathBuf)> {
    let (model, worker) = (conformance_model()?, worker_binary()?);
    let mut configuration = configuration(name, DEVELOPMENT);
    configuration.startup.sources = BTreeSet::from([DATA_SOURCE.to_owned()]);
    let staged = publications(&model, Path::new("unused"));
    let database = prepare(&model, &configuration, &staged.state());
    Some((configuration, publications(&model, &database), worker))
}

/// Verifies the compact JWS `receipt` with the receipt key of the tests (RCP-4.1).
fn verifies(receipt: &str) -> bool {
    use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
    let Some((input, signature)) = receipt.rsplit_once('.') else {
        return false;
    };
    let key = Ed25519KeyPair::from_pkcs8(&super::receipt_key_der()).unwrap();
    let Ok(signature) = accipiter_identity::base64url::decode(signature) else {
        return false;
    };
    UnparsedPublicKey::new(&ED25519, key.public_key().as_ref())
        .verify(input.as_bytes(), &signature)
        .is_ok()
}

/// The records of the audit log under `durable` that name `request_id`. Each object is a group,
/// the array of its records (AUD-6.5).
pub(super) fn audit_records(durable: &Path, request_id: &str) -> Vec<Value> {
    let mut records = Vec::new();
    let mut pending = vec![durable.join("audit")];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory)
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if let Ok(text) = std::fs::read_to_string(&path)
                && text.contains(request_id)
            {
                let Value::Array(group) = serde_json::from_str(&text).unwrap() else {
                    panic!("an audit object is a group");
                };
                records.extend(
                    group
                        .into_iter()
                        .filter(|record| record.to_string().contains(request_id)),
                );
            }
        }
    }
    records
}

/// The total amount of the one row of a `json` result.
fn total(document: &Value) -> i64 {
    let value = &document["rows"][0][0];
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
        .unwrap()
}

/// The request identifier and the signed receipt of the question in `json`, whose total must
/// be 22.
fn json_query(address: SocketAddr, token: &str) -> (String, String) {
    let body = QUESTION.replace("FORMAT", "json");
    let (status, headers, body) = post(address, "/v1/query", Some(token), &body);
    assert!(
        status.ends_with("200 OK"),
        "{status} {}",
        String::from_utf8_lossy(&body)
    );
    let document: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(total(&document), 22);
    let request_id = header(&headers, "accipiter-request-id").unwrap().to_owned();
    (request_id, document["receipt"].as_str().unwrap().to_owned())
}

/// The request identifier and the kept receipt of the question in `arrow` (API-4.2).
fn arrow_query(address: SocketAddr, token: &str) -> (String, String) {
    let body = QUESTION.replace("FORMAT", "arrow");
    let (status, headers, stream) = post(address, "/v1/query", Some(token), &body);
    assert!(status.ends_with("200 OK"), "{status}");
    assert_eq!(
        header(&headers, "content-type"),
        Some("application/vnd.apache.arrow.stream")
    );
    assert!(stream.ends_with(&[0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0]));
    let request_id = header(&headers, "accipiter-request-id").unwrap().to_owned();
    let (status, _, receipt) = exchange(
        address,
        &format!(
            "GET /v1/receipts/{request_id} HTTP/1.1\r\nHost: a\r\nAuthorization: Bearer {token}\r\n\
             Connection: close\r\n\r\n"
        ),
    );
    assert!(status.ends_with("200 OK"), "{status}");
    (request_id, String::from_utf8(receipt).unwrap())
}

/// The fingerprint a receipt states.
fn fingerprint(receipt: &str) -> Value {
    let payload = receipt.split('.').nth(1).unwrap();
    let payload = accipiter_identity::base64url::decode(payload).unwrap();
    let payload: Value = serde_json::from_slice(&payload).unwrap();
    payload["result"]["fingerprint"].clone()
}

#[test]
fn ops_1_1_end_to_end_a_query_in_json_and_in_arrow_with_receipts_and_audit_records() {
    let Some((configuration, publications, worker)) = serving("end-to-end") else {
        return;
    };
    let root = configuration
        .secrets_directory
        .as_ref()
        .unwrap()
        .parent()
        .unwrap();
    let durable = root.join("durable");
    let replica = Replica::start(configuration, publications, worker);
    let token = token(replica.address, "analyst-1");
    let (json_id, json_receipt) = json_query(replica.address, &token);
    let (arrow_id, arrow_receipt) = arrow_query(replica.address, &token);
    replica.stop();
    assert!(
        verifies(&json_receipt),
        "the receipt of the json result verifies"
    );
    assert!(verifies(&arrow_receipt), "the kept receipt verifies");
    assert_eq!(
        fingerprint(&json_receipt),
        fingerprint(&arrow_receipt),
        "RCP-3.5"
    );
    for request_id in [json_id, arrow_id] {
        let records = audit_records(&durable, &request_id);
        assert_eq!(
            records.len(),
            2,
            "a start and an end record of {request_id}"
        );
    }
}

/// The files under `root`, outside the declared places, with their sizes.
fn files_outside_places(root: &Path) -> BTreeSet<(PathBuf, u64)> {
    const PLACES: [&str; 4] = ["durable", "seals", "work", "local_temp"];
    let mut files = BTreeSet::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory)
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = entry.path();
            let is_place = path.parent() == Some(root)
                && PLACES
                    .iter()
                    .any(|place| path.file_name() == Some(place.as_ref()));
            if is_place {
                continue;
            }
            if path.is_dir() {
                pending.push(path);
            } else {
                let size = entry.metadata().map_or(0, |metadata| metadata.len());
                files.insert((path, size));
            }
        }
    }
    files
}

#[test]
fn ops_1_2_a_replica_keeps_nothing_on_disk_outside_the_declared_places() {
    let Some((configuration, publications, worker)) = serving("nothing-outside") else {
        return;
    };
    let root = configuration
        .secrets_directory
        .as_ref()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let before = files_outside_places(&root);
    let replica = Replica::start(configuration, publications, worker);
    let token = token(replica.address, "analyst-1");
    for format in ["json", "arrow"] {
        let (status, _, _) = post(
            replica.address,
            "/v1/query",
            Some(&token),
            &QUESTION.replace("FORMAT", format),
        );
        assert!(status.ends_with("200 OK"), "{status}");
    }
    replica.stop();
    assert_eq!(files_outside_places(&root), before);
}

#[test]
fn ops_1_3_two_replicas_over_the_same_stores_serve_any_request() {
    let Some((configuration, publications, worker)) = serving("two-replicas") else {
        return;
    };
    let durable = configuration
        .secrets_directory
        .as_ref()
        .unwrap()
        .parent()
        .unwrap()
        .join("durable");
    let mut other = super::configuration("two-replicas-other", DEVELOPMENT);
    other.startup = configuration.startup.clone();
    other.secrets_directory = configuration.secrets_directory.clone();
    let first = Replica::start(configuration, publications.clone(), worker.clone());
    let second = Replica::start(other, publications, worker);
    let token = token(first.address, "analyst-1");
    let (status, headers, _) = post(
        first.address,
        "/v1/query",
        Some(&token),
        &QUESTION.replace("FORMAT", "arrow"),
    );
    assert!(status.ends_with("200 OK"), "{status}");
    let request_id = header(&headers, "accipiter-request-id").unwrap().to_owned();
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
    first.stop();
    second.stop();
    assert_eq!(audit_records(&durable, &request_id).len(), 2);
}

#[test]
fn ops_1_5_a_replica_serves_with_the_rights_of_an_ordinary_user() {
    let Some((configuration, publications, worker)) = serving("no-privilege") else {
        return;
    };
    let root = configuration
        .secrets_directory
        .as_ref()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let replica = Replica::start(configuration, publications, worker);
    assert!(replica.address.port() >= 1024, "no privileged port");
    let token = token(replica.address, "analyst-1");
    let (status, _, _) = post(
        replica.address,
        "/v1/query",
        Some(&token),
        &QUESTION.replace("FORMAT", "json"),
    );
    assert!(status.ends_with("200 OK"), "{status}");
    replica.stop();
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let marker = root.join("owner-marker");
        std::fs::write(&marker, b"").unwrap();
        let user = std::fs::metadata(&marker).unwrap().uid();
        for place in ["durable", "seals", "work", "local_temp", "secrets"] {
            let metadata = std::fs::metadata(root.join(place)).unwrap();
            assert_eq!(
                metadata.uid(),
                user,
                "{place} belongs to the user that serves"
            );
            assert_eq!(
                metadata.mode() & 0o077,
                0,
                "{place} is private to that user"
            );
        }
    }
}
