//! `serve` with an issuer that does not answer (IDN-4.6, attack catalog row 31a): while tokens
//! with unknown `kid` values make the door refresh its keys, the tokens of another issuer and
//! `/healthz` are answered without waiting for it, and the requests that need that refresh wait
//! for one exchange.

use std::net::TcpListener;
use std::sync::atomic::AtomicUsize;

use accipiter_identity::base64url;

use super::*;

/// The longest a request that needs no exchange may take: far less than the 5 seconds an
/// exchange with the silent issuer lasts (IDN-4.4).
const PROMPT: Duration = Duration::from_secs(2);

/// The longest the test waits for a request held by the silent issuer.
const HELD: Duration = Duration::from_secs(20);

/// An issuer that accepts every connection and never answers on it.
struct SilentIssuer {
    address: SocketAddr,
    connections: Arc<AtomicUsize>,
    connected: mpsc::Receiver<()>,
}

impl SilentIssuer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let connections = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&connections);
        let (sender, connected) = mpsc::channel();
        std::thread::spawn(move || {
            let mut held = Vec::new();
            for stream in listener.incoming() {
                counted.fetch_add(1, Ordering::SeqCst);
                held.push(stream);
                let _ = sender.send(());
            }
        });
        Self {
            address,
            connections,
            connected,
        }
    }
}

/// The development configuration with the issuer `silent`, whose keys are read from the silent
/// issuer, and whose own address refuses connections, so the clock check of start-up does not
/// wait for it (OPS-1.4).
fn with_silent_issuer(silent: SocketAddr) -> String {
    format!(
        "{DEVELOPMENT}\n[[identity.issuers]]\nid = \"silent\"\nissuer = \"http://127.0.0.1:9\"\n\
         user_type = \"internal\"\nlane = \"screen\"\nadvertise = false\n\
         max_scopes = [\"accipiter:operate\"]\nalgorithms = [\"EdDSA\"]\n\
         jwks_uri = \"http://{silent}/certs\"\n"
    )
}

/// A token of the issuer `silent` that names the key `kid`, which no stored key set holds.
fn unknown_key_token(kid: &str) -> String {
    let part = |value: serde_json::Value| base64url::encode(&serde_json::to_vec(&value).unwrap());
    let header = part(serde_json::json!({"alg": "EdDSA", "kid": kid}));
    let claims = part(serde_json::json!({
        "iss": "http://127.0.0.1:9",
        "sub": "mallory",
        "aud": "https://a.test.example",
        "exp": 4_000_000_000_u64,
    }));
    format!("{header}.{claims}.{}", base64url::encode(&[7; 64]))
}

/// A token of the test issuer with the scope `accipiter:operate` (IDN-12.7).
fn development_token(address: SocketAddr) -> String {
    let body = r#"{"subject":"alice","scopes":["accipiter:operate"]}"#;
    let response = exchange(
        address,
        &format!(
            "POST /dev/token HTTP/1.1\r\nHost: a\r\nContent-Type: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        ),
    );
    let document = response.split("\r\n\r\n").nth(1).unwrap();
    let document: serde_json::Value = serde_json::from_str(document).unwrap();
    document["access_token"].as_str().unwrap().to_owned()
}

/// Sends `GET path` with `token` from a thread of its own; the status line arrives on the
/// returned channel.
fn get_on_thread(
    address: SocketAddr,
    path: &'static str,
    token: Option<String>,
) -> mpsc::Receiver<String> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let response = get(address, path, token.as_deref());
        let _ = sender.send(response.lines().next().unwrap_or_default().to_owned());
    });
    receiver
}

#[test]
fn idn_4_6_an_issuer_that_does_not_answer_holds_neither_other_tokens_nor_healthz() {
    let silent = SilentIssuer::start();
    let running = launch(configuration(
        "silent-issuer",
        &with_silent_issuer(silent.address),
    ));
    let address = running.address.unwrap();
    let development = development_token(address);
    let held: Vec<_> = ["unknown-1", "unknown-2"]
        .into_iter()
        .map(|kid| get_on_thread(address, "/v1/admin/status", Some(unknown_key_token(kid))))
        .collect();
    silent.connected.recv_timeout(HELD).unwrap();
    let health = get_on_thread(address, "/healthz", None);
    assert_eq!(
        health.recv_timeout(PROMPT).as_deref(),
        Ok("HTTP/1.1 200 OK")
    );
    let admitted = get_on_thread(address, "/v1/admin/status", Some(development));
    let admitted = admitted.recv_timeout(PROMPT).unwrap();
    assert!(admitted.starts_with("HTTP/1.1 501"), "{admitted}");
    for waiting in held {
        let refused = waiting.recv_timeout(HELD).unwrap();
        assert!(refused.starts_with("HTTP/1.1 401"), "{refused}");
    }
    assert_eq!(
        silent.connections.load(Ordering::SeqCst),
        1,
        "the requests that need the same refresh wait for one exchange"
    );
    running.stop();
}
