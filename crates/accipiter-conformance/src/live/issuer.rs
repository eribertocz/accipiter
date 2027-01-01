//! The issuers of the test identities, on this machine without encryption (IDN-2.4c): each one
//! serves its discovery document and its one key, and signs the tokens of its identities. They
//! take the place of the identity providers of TST-3.2, whose tokens have another check.

use std::sync::Arc;

use accipiter_contracts::base64::encode_url;
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};
use serde_json::{Map, Value, json};

use super::identity::Identity;
use super::listener::{Answering, Listener};
use crate::failure::Failure;

/// The issuers, by their identifier in the configurations, each with the byte that its invented
/// seed repeats.
const ISSUERS: [(&str, u8); 2] = [("company", 31), ("partners", 32)];

/// The life of a token, in seconds.
const LIFE_SECONDS: i64 = 300;

/// The issuers of a case.
pub struct Issuers {
    issuers: Vec<Issuer>,
}

/// One issuer.
struct Issuer {
    id: &'static str,
    key: Ed25519KeyPair,
    listener: Listener,
}

impl Issuers {
    /// Starts every issuer.
    ///
    /// # Errors
    ///
    /// [`Failure`] without a free port or a usable key.
    pub fn start() -> Result<Self, Failure> {
        let issuers = ISSUERS.into_iter().map(|(id, seed)| started(id, seed));
        Ok(Self {
            issuers: issuers.collect::<Result<_, _>>()?,
        })
    }

    /// The identifier and the address of each one.
    pub fn addresses(&self) -> impl Iterator<Item = (&'static str, String)> {
        let issuers = self.issuers.iter();
        issuers.map(|issuer| (issuer.id, address(&issuer.listener)))
    }

    /// Stops every issuer.
    pub fn stop(&mut self) {
        for issuer in &mut self.issuers {
            issuer.listener.stop();
        }
    }

    /// Starts every issuer again, at its address.
    ///
    /// # Errors
    ///
    /// [`Failure`] when an address is not free any more.
    pub fn resume(&mut self) -> Result<(), Failure> {
        let mut issuers = self.issuers.iter_mut();
        issuers.try_for_each(|issuer| issuer.listener.resume())
    }

    /// The token of `identity` for `audience`, issued at `now`, in seconds since the Unix epoch.
    ///
    /// # Errors
    ///
    /// [`Failure`] when no issuer has the identifier that the identity names.
    pub fn token(&self, identity: &Identity, audience: &str, now: i128) -> Result<String, Failure> {
        let mut issuers = self.issuers.iter();
        let issuer = issuers
            .find(|issuer| issuer.id == identity.issuer)
            .ok_or_else(|| Failure::new("issue a token", "the issuer does not exist"))?;
        let form = &identity.token;
        let expires = now + i128::from(form.expires_in_seconds.unwrap_or(LIFE_SECONDS));
        let mut claims = Map::new();
        for (name, value) in &identity.attributes {
            claims.insert(name.clone(), json!(value));
        }
        let audience = form.audience.as_deref().unwrap_or(audience);
        let fixed = json!({
            "iss": address(&issuer.listener), "sub": identity.subject, "aud": audience,
            "scope": identity.scopes.join(" "), "roles": identity.roles,
            "iat": expires - i128::from(LIFE_SECONDS), "exp": expires,
        });
        if let Value::Object(fixed) = fixed {
            claims.extend(fixed);
        }
        Ok(issuer.signed(&Value::Object(claims), form.has_altered_signature))
    }
}

impl Issuer {
    /// The compact JWS of `claims`.
    fn signed(&self, claims: &Value, is_altered: bool) -> String {
        let part = |value: &Value| encode_url(value.to_string().as_bytes());
        let header = json!({"alg": "EdDSA", "kid": self.id, "typ": "at+jwt"});
        let input = format!("{}.{}", part(&header), part(claims));
        let mut signature = self.key.sign(input.as_bytes()).as_ref().to_vec();
        if is_altered && let Some(byte) = signature.first_mut() {
            *byte ^= 1;
        }
        format!("{input}.{}", encode_url(&signature))
    }
}

/// The issuer `id`, whose key comes from the seed that repeats `seed`.
fn started(id: &'static str, seed: u8) -> Result<Issuer, Failure> {
    let key = Ed25519KeyPair::from_seed_unchecked(&[seed; 32])
        .map_err(|error| Failure::new("read the key of an issuer", error))?;
    let keys = json!({"keys": [{
        "kty": "OKP", "crv": "Ed25519", "kid": id, "use": "sig",
        "x": encode_url(key.public_key().as_ref()),
    }]})
    .to_string();
    let answering: Answering = Arc::new(move |head, _| {
        if head.starts_with("GET /keys ") {
            return keys.clone();
        }
        // The address is the one that the client asked, which is that of this issuer.
        let host = head.lines().filter_map(|line| line.split_once(": "));
        let mut host = host.filter(|(name, _)| name.eq_ignore_ascii_case("host"));
        let address = format!("http://{}", host.next().map_or("", |(_, value)| value));
        json!({"issuer": address, "jwks_uri": format!("{address}/keys")}).to_string()
    });
    Ok(Issuer {
        id,
        key,
        listener: Listener::start(answering)?,
    })
}

/// The address of the issuer that listens on `listener`.
fn address(listener: &Listener) -> String {
    format!("http://localhost:{}", listener.port())
}
