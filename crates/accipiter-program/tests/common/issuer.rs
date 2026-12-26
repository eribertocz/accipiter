//! An issuer on this computer without encryption, at `http://localhost:<port>` (IDN-2.4c): its
//! discovery document, its one Ed25519 key, and the tokens it signs.

#![allow(
    dead_code,
    reason = "each test that includes this file uses only a part of the issuer"
)]

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use accipiter_contracts::base64;
use accipiter_core::{Clock as _, SystemClock};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};
use serde_json::{Value, json};

/// What `alice` may have, in the claim `permissions` of every token (IDN-6.2a).
const PERMISSIONS: &str = "accipiter:query accipiter:discover";

/// A running issuer. It serves until the test program ends.
pub struct LocalIssuer {
    /// Its address, the `iss` of its tokens.
    pub address: String,
    key: Ed25519KeyPair,
    down: Arc<AtomicBool>,
}

impl LocalIssuer {
    /// Starts the issuer on a free port.
    pub fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port is free");
        let port = listener.local_addr().expect("it has an address").port();
        let address = format!("http://localhost:{port}");
        let key = Ed25519KeyPair::from_seed_unchecked(&[21; 32]).expect("the seed is a key");
        let discovery = json!({"issuer": address, "jwks_uri": format!("{address}/keys")});
        let keys = json!({"keys": [{
            "kty": "OKP", "crv": "Ed25519", "kid": "local-1", "use": "sig",
            "x": base64::encode_url(key.public_key().as_ref()),
        }]});
        let down = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&down);
        std::thread::spawn(move || serve(&listener, &discovery, &keys, &stopped));
        Self { address, key, down }
    }

    /// Stops answering, or answers again: a request while it is down has its connection closed.
    pub fn set_down(&self, down: bool) {
        self.down.store(down, Ordering::SeqCst);
    }

    /// A token of `alice` for `audience` with `scope`, valid for five minutes.
    pub fn token(&self, audience: &str, scope: &str) -> String {
        let mut claims = self.claims("alice", audience, scope);
        claims["permissions"] = json!(PERMISSIONS);
        self.sign(&claims)
    }

    /// A token of `subject`, whose attribute `region` is `region`, for `audience` with `scope`,
    /// valid for five minutes.
    pub fn token_of(&self, subject: &str, region: &str, audience: &str, scope: &str) -> String {
        let mut claims = self.claims(subject, audience, scope);
        claims["region"] = json!(region);
        self.sign(&claims)
    }

    /// The claims of every token, valid for five minutes.
    fn claims(&self, subject: &str, audience: &str, scope: &str) -> Value {
        let now = SystemClock::new().now_utc().unix_nanoseconds() / 1_000_000_000;
        let now = i64::try_from(now).expect("the time fits");
        json!({
            "iss": self.address, "sub": subject, "aud": audience, "scope": scope,
            "iat": now, "exp": now + 300, "roles": ["analyst"],
        })
    }

    /// The token of `claims`.
    fn sign(&self, claims: &Value) -> String {
        let header = json!({"alg": "EdDSA", "kid": "local-1"});
        let part = |value: &Value| base64::encode_url(value.to_string().as_bytes());
        let input = format!("{}.{}", part(&header), part(claims));
        let signature = self.key.sign(input.as_bytes());
        format!("{input}.{}", base64::encode_url(signature.as_ref()))
    }
}

/// Answers every request with the keys at `/keys` and with the discovery document elsewhere,
/// except while it is `down`.
fn serve(listener: &TcpListener, discovery: &Value, keys: &Value, down: &AtomicBool) {
    for stream in listener.incoming() {
        let mut stream = stream.expect("a connection is accepted");
        if down.load(Ordering::SeqCst) {
            continue;
        }
        let mut request = [0_u8; 4096];
        let read = stream.read(&mut request).unwrap_or(0);
        let body = if request[..read].starts_with(b"GET /keys ") {
            keys.to_string()
        } else {
            discovery.to_string()
        };
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n{body}",
            body.len()
        );
    }
}
