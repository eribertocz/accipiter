//! The public seal keys (AUD-8.3b): each replica writes the public key of its seal signing key to
//! the seals place, `seal-keys/<kid>.json`, as an RFC 8037 JWK, only if absent; verification
//! reads keys from there through the API, or from a JSON Web Key Set the operator trusts through
//! the command (AUD-8.4a).

use std::collections::BTreeMap;
use std::fmt;

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use serde_json::{Map, Value, json};

use accipiter_contracts::base64;
use accipiter_contracts::canonical::canonical_json;
use accipiter_ports::{ObjectKey, ObjectStore, StoreError};

use super::key::SealKey;
use crate::chain::sha256_reference;

/// The first segment of the keys of the public seal keys (AUD-8.3b).
pub(crate) const PREFIX: &str = "seal-keys";
/// The length of an Ed25519 public key.
const PUBLIC_KEY_BYTES: usize = 32;

/// The key set is not a JSON Web Key Set of Ed25519 public keys (RFC 7517, RFC 8037). It carries
/// nothing of the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeySetRejected;

impl fmt::Display for KeySetRejected {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the key set is not a JSON Web Key Set of Ed25519 public keys")
    }
}

impl std::error::Error for KeySetRejected {}

/// The public seal keys verification trusts, by `kid` (AUD-7.1a).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SealKeySet {
    keys: BTreeMap<String, Vec<u8>>,
}

impl SealKeySet {
    /// The keys of the JSON Web Key Set `bytes`, `{"keys": [...]}`: each an RFC 8037 JWK with
    /// `kty = "OKP"`, `crv = "Ed25519"` and `x`, and, if present, the `kid` of AUD-7.1a.
    ///
    /// # Errors
    ///
    /// [`KeySetRejected`] when `bytes` is not such a set.
    pub fn from_jwks(bytes: &[u8]) -> Result<Self, KeySetRejected> {
        let value: Value = serde_json::from_slice(bytes).map_err(|_| KeySetRejected)?;
        let listed = value
            .get("keys")
            .and_then(Value::as_array)
            .ok_or(KeySetRejected)?;
        let mut set = Self::default();
        for jwk in listed {
            let (kid, key) = read_jwk(jwk).ok_or(KeySetRejected)?;
            set.keys.insert(kid, key);
        }
        Ok(set)
    }

    /// Adds the public key of `key`, the seal signing key of an installation (ADM-10.9).
    #[must_use]
    pub fn with_key_of(mut self, key: &SealKey) -> Self {
        self.keys
            .insert(key.kid().to_owned(), key.public_key().to_vec());
        self
    }

    /// The keys of `seal-keys/` in the seals place `seals` (AUD-8.3b). A file that does not read
    /// as a key is left out: a seal signed with it fails its signature.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when the place cannot be listed or read.
    pub(crate) async fn from_place<S: ObjectStore + ?Sized>(seals: &S) -> Result<Self, StoreError> {
        let prefix = ObjectKey::new(PREFIX).ok_or(StoreError::Unavailable)?;
        let mut set = Self::default();
        for entry in seals.list(Some(&prefix)).await? {
            let Some(stored) = seals.read(&entry.key).await? else {
                continue;
            };
            let read = serde_json::from_slice::<Value>(&stored.bytes)
                .ok()
                .and_then(|jwk| read_jwk(&jwk));
            if let Some((kid, key)) = read {
                set.keys.insert(kid, key);
            }
        }
        Ok(set)
    }

    /// Whether the set has the public key `kid`.
    pub(crate) fn contains(&self, kid: &str) -> bool {
        self.keys.contains_key(kid)
    }

    /// Whether `signature` over `message` verifies with the key `kid`; `false` when the set has
    /// no such key.
    pub(crate) fn verifies(&self, kid: &str, message: &[u8], signature: &[u8]) -> bool {
        self.keys.get(kid).is_some_and(|key| {
            UnparsedPublicKey::new(&ED25519, key)
                .verify(message, signature)
                .is_ok()
        })
    }
}

/// Whether `bytes` are the public key that the key `object` of the seals place names (AUD-8.3b).
pub(crate) fn is_public_key(object: &ObjectKey, bytes: &[u8]) -> bool {
    let Some((kid, _)) = serde_json::from_slice(bytes)
        .ok()
        .and_then(|jwk| read_jwk(&jwk))
    else {
        return false;
    };
    let digits = kid.strip_prefix("sha256:").unwrap_or(&kid);
    object.as_str() == format!("{PREFIX}/{digits}.json")
}

/// The `kid` and the public key of the JWK `jwk`, when it is an Ed25519 key whose `kid`, if
/// present, is its own.
fn read_jwk(jwk: &Value) -> Option<(String, Vec<u8>)> {
    let text = |name: &str| jwk.get(name).and_then(Value::as_str);
    let ed25519 = text("kty") == Some("OKP") && text("crv") == Some("Ed25519");
    ed25519.then_some(())?;
    let key = base64::decode_url(text("x")?)?;
    (key.len() == PUBLIC_KEY_BYTES).then_some(())?;
    let kid = sha256_reference(&key);
    let own = jwk
        .get("kid")
        .is_none_or(|stated| stated.as_str() == Some(kid.as_str()));
    own.then_some((kid, key))
}

/// The JWK of the public key of `key` (RFC 8037): `kty`, `crv`, `x` and `kid`.
fn public_jwk(key: &SealKey) -> Map<String, Value> {
    let mut jwk = Map::new();
    jwk.insert("kty".to_owned(), json!("OKP"));
    jwk.insert("crv".to_owned(), json!("Ed25519"));
    jwk.insert("x".to_owned(), json!(base64::encode_url(key.public_key())));
    jwk.insert("kid".to_owned(), json!(key.kid()));
    jwk
}

/// Writes the public key of `key` to the seals place `seals` as `seal-keys/<kid>.json`, where
/// `<kid>` is the 64 hexadecimal digits of AUD-7.1a, only if absent (AUD-8.3b). A key already
/// there is kept: keys are never replaced or deleted.
///
/// # Errors
///
/// [`StoreError::Unavailable`] when the place cannot be written.
pub async fn publish_seal_key<S: ObjectStore + ?Sized>(
    seals: &S,
    key: &SealKey,
) -> Result<(), StoreError> {
    let digits = key.kid().strip_prefix("sha256:").unwrap_or(key.kid());
    let object =
        ObjectKey::new(&format!("{PREFIX}/{digits}.json")).ok_or(StoreError::Unavailable)?;
    let canonical =
        canonical_json(&Value::Object(public_jwk(key))).map_err(|_| StoreError::Unavailable)?;
    seals
        .create(&object, canonical.into_bytes())
        .await
        .map(|_| ())
}
