//! An issuer on this computer without encryption, at `http://localhost:<port>` (IDN-2.4c): its
//! discovery document, its one Ed25519 key, and the tokens it signs.

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener};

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
        std::thread::spawn(move || serve(&listener, &discovery, &keys));
        Self { address, key }
    }

    /// A token of `alice` for `audience` with `scope`, valid for five minutes.
    pub fn token(&self, audience: &str, scope: &str) -> String {
        let now = SystemClock::new().now_utc().unix_nanoseconds() / 1_000_000_000;
        let now = i64::try_from(now).expect("the time fits");
        self.sign(&json!({
            "iss": self.address, "sub": "alice", "aud": audience, "scope": scope,
            "iat": now, "exp": now + 300, "roles": ["analyst"], "permissions": PERMISSIONS,
        }))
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

/// Answers every request with the keys at `/keys` and with the discovery document elsewhere.
fn serve(listener: &TcpListener, discovery: &Value, keys: &Value) {
    for stream in listener.incoming() {
        let mut stream = stream.expect("a connection is accepted");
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
