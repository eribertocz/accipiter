//! The issuer of the load test, on this machine without encryption (IDN-2.4c): its discovery
//! document, its one key, and the tokens of the generated users.

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};

use accipiter_contracts::base64;
use accipiter_ports::{Clock as _, SystemClock};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};
use serde_json::{Value, json};

use super::LoadError;

/// The client whose users go to the lane `agents` (LIM-2.2a).
pub const ASSISTANT: &str = "load-assistant";

/// The client of the people, who go to the lane `screen`.
pub const BROWSER: &str = "load-browser";

/// The role of every user: the one that reads the model.
pub const ROLE: &str = "analyst";

/// The seed of the invented key of the issuer.
const SEED: [u8; 32] = [21; 32];

/// The life of a token, in seconds: longer than the test.
const LIFE_SECONDS: i128 = 3_600;

/// A running issuer, which serves until the program ends.
pub struct LocalIssuer {
    address: String,
    key: Ed25519KeyPair,
}

impl LocalIssuer {
    /// Starts the issuer on a free port.
    ///
    /// # Errors
    ///
    /// [`LoadError`] without a free port or a usable key.
    pub fn start() -> Result<Self, LoadError> {
        let failed = |error| LoadError::new("start the issuer", error);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(failed)?;
        let port = listener.local_addr().map_err(failed)?.port();
        let address = format!("http://localhost:{port}");
        let key = Ed25519KeyPair::from_seed_unchecked(&SEED)
            .map_err(|error| LoadError::new("read the key of the issuer", error))?;
        let discovery = json!({"issuer": address, "jwks_uri": format!("{address}/keys")});
        let keys = json!({"keys": [{
            "kty": "OKP", "crv": "Ed25519", "kid": "load-1", "use": "sig",
            "x": base64::encode_url(key.public_key().as_ref()),
        }]});
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                answer(stream, &discovery, &keys);
            }
        });
        Ok(Self { address, key })
    }

    /// Its address, the `iss` of its tokens.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }

    /// A token of `subject` through `client` for `audience`, with the scopes `scope`.
    #[must_use]
    pub fn token(&self, audience: &str, subject: &str, client: &str, scope: &str) -> String {
        let now = SystemClock::new().now_utc().unix_nanoseconds() / 1_000_000_000;
        let header = json!({"alg": "EdDSA", "kid": "load-1"});
        let claims = json!({
            "iss": self.address, "sub": subject, "aud": audience, "client_id": client,
            "scope": scope, "roles": [ROLE], "iat": now, "exp": now + LIFE_SECONDS,
        });
        let part = |value: &Value| base64::encode_url(value.to_string().as_bytes());
        let input = format!("{}.{}", part(&header), part(&claims));
        let signature = self.key.sign(input.as_bytes());
        format!("{input}.{}", base64::encode_url(signature.as_ref()))
    }
}

/// Answers the request of `stream` with the keys at `/keys` and the discovery document elsewhere.
fn answer(mut stream: TcpStream, discovery: &Value, keys: &Value) {
    let mut request = [0_u8; 4096];
    let read = stream.read(&mut request).unwrap_or(0);
    let asks_keys = request
        .get(..read)
        .is_some_and(|request| request.starts_with(b"GET /keys "));
    let body = if asks_keys { keys } else { discovery }.to_string();
    // A client that left is not a failure of the issuer.
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
}
