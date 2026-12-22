//! The published receipt keys as a verifier reads them: a JWKS document as
//! `/.well-known/accipiter-receipt-keys` serves it (RCP-4.3, RCP-4.6a), from a file or from the
//! durable place.

use accipiter_contracts::base64;
use accipiter_ports::{ObjectStore, UtcTimestamp};
use serde_json::{Map, Value};

use crate::error::ReceiptError;
use crate::jws::ALGORITHM;
use crate::key::thumbprint;
use crate::key_set::receipt_key_set;
use crate::time::parse_rfc3339;

/// The length of an Ed25519 public key, in bytes (RFC 8032).
const PUBLIC_KEY_LENGTH: usize = 32;

/// One published key: its `kid`, its public key and the instants of RCP-4.3.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PublishedKey {
    pub(crate) kid: String,
    pub(crate) public_key: Vec<u8>,
    pub(crate) signs_from: UtcTimestamp,
    pub(crate) revoked_from: Option<UtcTimestamp>,
}

impl PublishedKey {
    /// The key a JWK of the document states, or `None` when it is not a receipt key of RCP-4.3:
    /// an Ed25519 `OKP` key for `EdDSA` signatures whose `kid` is the thumbprint of its `x`, with
    /// an RFC 3339 `accipiter_signs_from` and, if present, an RFC 3339 `accipiter_revoked_from`.
    fn from_jwk(jwk: &Map<String, Value>) -> Option<Self> {
        let text = |name: &str| jwk.get(name).and_then(Value::as_str);
        let shaped = text("kty") == Some("OKP")
            && text("crv") == Some("Ed25519")
            && text("use") == Some("sig")
            && text("alg") == Some(ALGORITHM);
        let x = text("x")?;
        let kid = text("kid")?;
        let public_key = base64::decode_url(x)?;
        let instant = |name: &str| text(name).and_then(parse_rfc3339);
        let signs_from = instant("accipiter_signs_from")?;
        let revoked_from = match jwk.get("accipiter_revoked_from") {
            None => None,
            Some(_) => Some(instant("accipiter_revoked_from")?),
        };
        let valid = shaped && public_key.len() == PUBLIC_KEY_LENGTH && kid == thumbprint(x);
        valid.then(|| Self {
            kid: kid.to_owned(),
            public_key,
            signs_from,
            revoked_from,
        })
    }
}

/// The keys of a JWKS document of receipt keys (RCP-4.3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PublishedKeys {
    keys: Vec<PublishedKey>,
}

impl PublishedKeys {
    /// The keys of the JWKS document `text`, or `None` when it is not an object with a `keys`
    /// list of receipt keys of RCP-4.3.
    #[must_use]
    pub fn from_jwks(text: &[u8]) -> Option<Self> {
        let document: Value = serde_json::from_slice(text).ok()?;
        let keys = document
            .get("keys")?
            .as_array()?
            .iter()
            .map(|jwk| PublishedKey::from_jwk(jwk.as_object()?))
            .collect::<Option<Vec<_>>>()?;
        Some(Self { keys })
    }

    /// The keys the durable place `store` publishes, with their revocations (RCP-4.3,
    /// RCP-4.6a).
    ///
    /// # Errors
    ///
    /// As [`receipt_key_set`].
    pub(crate) async fn from_store<S: ObjectStore + ?Sized>(
        store: &S,
    ) -> Result<Self, ReceiptError> {
        let document = receipt_key_set(store).await?;
        Self::from_jwks(document.as_bytes()).ok_or(ReceiptError::Internal)
    }

    /// The key whose `kid` is `kid`.
    pub(crate) fn find(&self, kid: &str) -> Option<&PublishedKey> {
        self.keys.iter().find(|key| key.kid == kid)
    }
}
