//! `serve` in process: it starts on an ephemeral loopback port, answers, and stops (ADM-2.12,
//! API-1.4, IDN-12.6, IDN-12.7).

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use accipiter_storage::places::ExpectedReplicas;

use super::*;

mod administration;
mod audit_key;
mod connect;
mod deadlines;
mod end_to_end;
mod issuers;
mod key_reuse;
mod local_places;
mod shutdown;
mod storage;
mod time_zones;
mod tls;
mod trust_bundle;
use crate::configuration::{
    BUSINESS_TIME_ZONE, GENERAL_LIMITS, MERGUS_CATALOG, SESSION_KEYS, STARTUP_KEYS,
};
use deadlines::{PATIENCE, awaited};
pub(super) use storage::local_storage;

/// The Ed25519 private key of RFC 8410, section 10.3: the receipt key of the tests.
const RECEIPT_KEY: &str = "-----BEGIN PRIVATE KEY-----\n\
MC4CAQAwBQYDK2VwBCIEINTuctv5E1hK1bbY8fdp+K06/nwoy/HU++CXqI9EdVhC\n\
-----END PRIVATE KEY-----\n";

/// The ticket-signing key of the tests, another key than [`RECEIPT_KEY`] (SES-2.3).
const SESSION_KEY: &str = "-----BEGIN PRIVATE KEY-----\n\
MC4CAQAwBQYDK2VwBCIEIF5eXl5eXl5eXl5eXl5eXl5eXl5eXl5eXl5eXl5eXl5e\n\
-----END PRIVATE KEY-----\n";

/// The seal signing key of the tests, another key than the two above (AUD-7.2).
const SEAL_KEY: &str = "-----BEGIN PRIVATE KEY-----\n\
MC4CAQAwBQYDK2VwBCIEIHp6enp6enp6enp6enp6enp6enp6enp6enp6enp6enp6\n\
-----END PRIVATE KEY-----\n";

const UPSTREAM: &str = "environment = \"test\"\n[identity]\nresource = \"https://a.test.example\"\n\
                        [doors.api]\nenabled = true\nlisten = \"127.0.0.1:0\"\n\
                        [doors.api.tls]\nmode = \"upstream\"\n";

const DEVELOPMENT: &str = "environment = \"development\"\n[identity]\n\
                           resource = \"https://a.test.example\"\ndev_issuer = true\n\
                           [doors.api]\nenabled = true\nlisten = \"127.0.0.1:0\"\n";

/// The receipt key of the tests in PKCS#8 DER: the key of [`RECEIPT_KEY`].
pub(super) fn receipt_key_der() -> Vec<u8> {
    vec![
        0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04,
        0x20, 0xd4, 0xee, 0x72, 0xdb, 0xf9, 0x13, 0x58, 0x4a, 0xd5, 0xb6, 0xd8, 0xf1, 0xf7, 0x69,
        0xf8, 0xad, 0x3a, 0xfe, 0x7c, 0x28, 0xcb, 0xf1, 0xd4, 0xfb, 0xe0, 0x97, 0xa8, 0x8f, 0x44,
        0x75, 0x58, 0x42,
    ]
}

/// The owner digest key of the tests: 32 invented bytes in base64url, other than the master key
/// of the audit log (OPS-2.14a, OPS-4.1a).
pub(super) const OWNER_DIGEST_KEY: &str = "T09PT09PT09PT09PT09PT09PT09PT09PT09PT09PT08
";

/// The configuration `text` with the general limits, the Mergus catalog and the start-up keys
/// of the reference; its places are local directories of the test, for one replica (OPS-2.9); its
/// secrets directory holds the receipt key, the ticket-signing key, the seal signing key, the
/// master key of the audit log and the owner digest key.
pub(super) fn configuration(name: &str, text: &str) -> Configuration {
    let directory =
        std::env::temp_dir().join(format!("accipiter-serve-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let path = directory.join("accipiter.toml");
    std::fs::write(
        &path,
        format!(
            "{BUSINESS_TIME_ZONE}{text}{GENERAL_LIMITS}{MERGUS_CATALOG}{STARTUP_KEYS}{SESSION_KEYS}"
        ),
    )
    .unwrap();
    let mut loaded = load(&[path], &reference_schema().schema).unwrap();
    loaded.startup.storage = local_storage(&directory);
    loaded.startup.expected_replicas = ExpectedReplicas::One;
    let secrets = private_directory(&directory, "secrets");
    let keys = [
        ("accipiter_receipt_key", RECEIPT_KEY),
        ("accipiter_session_key", SESSION_KEY),
        ("accipiter_audit_seal_key", SEAL_KEY),
        ("accipiter_audit_master_key", audit_key::MASTER_KEY),
        ("accipiter_owner_digest_key", OWNER_DIGEST_KEY),
    ];
    for (name, key) in keys {
        std::fs::write(secrets.join(name), key).unwrap();
        restrict(&secrets.join(name), 0o600);
    }
    loaded.secrets_directory = Some(secrets);
    loaded
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) {}

/// A directory `name` under `root`, readable by its owner only.
pub(super) fn private_directory(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    std::fs::create_dir_all(&path).unwrap();
    restrict(&path, 0o700);
    path
}

/// A running `serve`: its address, and the flag that stops it.
struct Running {
    address: Option<SocketAddr>,
    stop: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

/// Launches `serve` with the telemetry of the program and no endpoint, as `serve` runs. Every
/// server thread of these tests has the program's subscriber as its default: while only one
/// dispatcher is alive, `tracing` computes the interest of a callsite registered for the first
/// time from the default of the thread that hits it; a thread without the program's subscriber
/// would cache `never` for a callsite of the door, and another test's subscriber would then miss
/// its events.
fn launch(configuration: Configuration) -> Running {
    let (telemetry, _) = crate::telemetry::tests::started(None, crate::telemetry::EXCHANGE_TIME);
    launch_with(configuration, telemetry.dispatch().clone())
}

/// Launches `serve` on its runtime, with `dispatch` as the subscriber of its threads.
fn launch_with(configuration: Configuration, dispatch: tracing::Dispatch) -> Running {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stop);
    let (sender, receiver) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let _subscriber = tracing::dispatcher::set_default(&dispatch);
        let runtime = runtime(&dispatch).unwrap();
        runtime.block_on(async move {
            let worker = PathBuf::from("accipiter-worker");
            let (door, sealer) =
                start_serving(configuration, Arc::new(Publications::new()), None, worker)
                    .await
                    .unwrap();
            let address = door.as_ref().map(|door| door.local_address().unwrap());
            sender.send(address).unwrap();
            let stopped = until_stopped(door, async move {
                while !flag.load(Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                Ok(())
            })
            .await;
            sealer.shutdown().await.unwrap();
            assert_eq!(stopped, Ok(()));
        });
    });
    let address = awaited(&receiver, "the address of the started serve");
    Running {
        address,
        stop,
        thread,
    }
}

impl Running {
    fn stop(self) {
        self.stop.store(true, Ordering::SeqCst);
        self.thread.join().unwrap();
    }
}

/// Sends one HTTP/1.1 request and returns the whole response.
fn exchange(address: SocketAddr, request: &str) -> String {
    let mut stream = TcpStream::connect(address).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

fn get(address: SocketAddr, path: &str, token: Option<&str>) -> String {
    let authorization = token.map_or_else(String::new, |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    exchange(
        address,
        &format!("GET {path} HTTP/1.1\r\nHost: a\r\n{authorization}Connection: close\r\n\r\n"),
    )
}

#[test]
fn adm_2_12_serve_starts_on_an_ephemeral_loopback_port_answers_healthz_and_stops() {
    let running = launch(configuration("upstream", UPSTREAM));
    let address = running.address.unwrap();
    assert!(address.ip().is_loopback());
    assert_ne!(address.port(), 0);
    assert!(get(address, "/healthz", None).starts_with("HTTP/1.1 200"));
    let mut kept_alive = held(address);
    kept_alive
        .write_all(b"GET /healthz HTTP/1.1\r\nHost: a\r\n\r\n")
        .unwrap();
    let mut answer = [0; 12];
    kept_alive
        .read_exact(&mut answer)
        .expect("waited for the answer on the kept-alive connection");
    assert_eq!(&answer, b"HTTP/1.1 200");
    let silent = held(address);
    running.stop();
    let closed = "the stopped server closing a held connection";
    assert!(closed_by_the_server(kept_alive), "waited for {closed}");
    assert!(closed_by_the_server(silent), "waited for {closed}");
}

/// A connection to `address` that the test holds across the stop, with its read timeout of
/// [`PATIENCE`] set while the server still runs: on macOS, setting it on a connection the server
/// has already reset fails with `EINVAL`.
fn held(address: SocketAddr) -> TcpStream {
    let stream = TcpStream::connect(address).unwrap();
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    stream
}

/// Whether the peer of `stream`, a [`held`] connection, has closed it: reading what remains ends
/// with the end of the stream or a reset, not with the timeout. This observes the stopped server
/// on connections the test holds, which no other test can take, unlike a port freed by the stop
/// (ADM-2.12). It only reads: it sets no socket option after the stop.
fn closed_by_the_server(mut stream: TcpStream) -> bool {
    let mut remaining = Vec::new();
    match stream.read_to_end(&mut remaining) {
        Ok(_) => true,
        Err(error) => !matches!(
            error.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        ),
    }
}

#[test]
fn api_1_4_with_the_door_turned_off_nothing_listens() {
    let text = UPSTREAM.replace("enabled = true", "enabled = false");
    let running = launch(configuration("off", &text));
    assert_eq!(running.address, None);
    running.stop();
}

#[test]
fn idn_12_6_a_token_of_post_dev_token_passes_through_idn_3() {
    let running = launch(configuration("development", DEVELOPMENT));
    let address = running.address.unwrap();
    let body = r#"{"subject":"alice","scopes":["accipiter:operate"]}"#;
    let response = exchange(
        address,
        &format!(
            "POST /dev/token HTTP/1.1\r\nHost: a\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    );
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    let document = response.split("\r\n\r\n").nth(1).unwrap();
    let document: serde_json::Value = serde_json::from_str(document).unwrap();
    assert_eq!(document["token_type"], "Bearer");
    assert_eq!(document["expires_in"], 300);
    let token = document["access_token"].as_str().unwrap();
    let admitted = get(address, "/v1/admin/status", Some(token));
    assert!(admitted.starts_with("HTTP/1.1 501"), "{admitted}");
    let forged = format!("{token}x");
    let refused = get(address, "/v1/admin/status", Some(&forged));
    assert!(refused.starts_with("HTTP/1.1 401"), "{refused}");
    running.stop();
}

#[test]
fn idn_12_4_every_start_in_development_mode_writes_one_warning_line() {
    assert_eq!(DEVELOPMENT_WARNING.lines().count(), 1);
    assert_eq!(
        DEVELOPMENT_WARNING,
        "WARNING: development mode: the test issuer accepts tokens from POST /dev/token; never use it in production\n"
    );
}

#[test]
fn api_2_2_a_stop_signal_that_cannot_be_awaited_is_a_failure() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let stopped = runtime.block_on(until_stopped(None, async { Err(ServeFailure::Signal) }));
    assert_eq!(stopped, Err(ServeFailure::Signal));
    assert_eq!(
        ServeFailure::Signal.line(),
        "ACC_INTERNAL: cannot wait for the stop signal\n"
    );
    assert_eq!(
        ServeFailure::DoorStopped.line(),
        "ACC_INTERNAL: the door stopped\n"
    );
}

#[test]
fn ops_5_4_the_door_counts_each_request_with_its_outcome() {
    use crate::telemetry::endpoint::METRICS_PATH;
    use crate::telemetry::tests::protobuf::exported_metrics;
    use crate::telemetry::tests::receiver::{Behavior, Receiver};
    use crate::telemetry::tests::started;

    let receiver = Receiver::start(Behavior::Answering);
    let (telemetry, _) = started(Some(&receiver.endpoint), crate::telemetry::EXCHANGE_TIME);
    let running = launch_with(
        configuration("counted", UPSTREAM),
        telemetry.dispatch().clone(),
    );
    let address = running.address.unwrap();
    assert!(get(address, "/healthz", None).starts_with("HTTP/1.1 200"));
    assert!(get(address, "/healthz?x=1", None).starts_with("HTTP/1.1 400"));
    running.stop();
    telemetry.flush();
    let exported = exported_metrics(&receiver.on(METRICS_PATH)[0].body);
    let names: Vec<&str> = exported.iter().map(|metric| metric.name.as_str()).collect();
    let sealing = "accipiter_sealing_delay_seconds";
    assert_eq!(names, ["accipiter_requests_total", sealing]);
    assert_eq!(exported[0].labels.len(), 2);
    assert_eq!(exported[1].metric_type, "gauge");
    assert_eq!(exported[1].labels, [Vec::<String>::new()]);
    let body = &receiver.on(METRICS_PATH)[0].body;
    for value in ["api", "none", "ok", "invalid_request"] {
        assert!(
            body.windows(value.len())
                .any(|window| window == value.as_bytes()),
            "{value}"
        );
    }
    telemetry.shutdown();
}

#[test]
fn ops_5_5_a_hanging_destination_changes_neither_the_answer_nor_its_time() {
    use crate::telemetry::endpoint::TRACES_PATH;
    use crate::telemetry::tests::receiver::{Behavior, Receiver};
    use crate::telemetry::tests::started;

    let hanging = Receiver::start(Behavior::Hanging);
    let (telemetry, _) = started(Some(&hanging.endpoint), PATIENCE);
    let telemetry = Arc::new(telemetry);
    tracing::dispatcher::with_default(telemetry.dispatch(), || {
        let span = tracing::info_span!(
            "request",
            request_id = "01890a5d-ac96-774b-bcce-b302099a8057"
        );
        let _entered = span.enter();
    });
    let flushing = Arc::clone(&telemetry);
    let (flushed_sender, flushed) = mpsc::channel();
    std::thread::spawn(move || {
        flushing.flush();
        let _ = flushed_sender.send(());
    });
    assert!(!hanging.on(TRACES_PATH).is_empty());
    let observed = launch_with(
        configuration("hanging", UPSTREAM),
        telemetry.dispatch().clone(),
    );
    let plain = launch(configuration("plain", UPSTREAM));
    for path in ["/healthz", "/healthz?x=1", "/v1/admin/status"] {
        let (sender, answers) = mpsc::channel();
        let (first, second) = (observed.address.unwrap(), plain.address.unwrap());
        std::thread::spawn(move || {
            let status = |response: String| response.lines().next().map(str::to_owned);
            let _ = sender.send((
                status(get(first, path, None)),
                status(get(second, path, None)),
            ));
        });
        let (with_telemetry, without) = awaited(&answers, path);
        assert_eq!(with_telemetry, without, "{path}");
        assert_eq!(
            flushed.try_recv(),
            Err(mpsc::TryRecvError::Empty),
            "{path} is answered while the export to the hanging destination still waits"
        );
    }
    observed.stop();
    plain.stop();
}
