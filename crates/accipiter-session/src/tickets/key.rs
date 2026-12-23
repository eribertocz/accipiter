//! The private key that signs session tickets. Only this crate holds it (ENG-1.4), and it signs
//! nothing but tickets (SES-2.3).

use std::fmt;

use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};

use accipiter_contracts::base64;

/// The length of an Ed25519 public key, in bytes (RFC 8032).
const PUBLIC_KEY_LENGTH: usize = 32;

/// The key does not read as an Ed25519 private key in PKCS#8 (OPS-4.1a). It carries nothing of
/// the key (ENG-3.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyRejected;

impl fmt::Display for KeyRejected {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the session ticket signing key is not an Ed25519 PKCS#8 key")
    }
}

impl std::error::Error for KeyRejected {}

/// The Ed25519 key of `sessions.signing_key`, which signs session tickets (SES-2.9), with its
/// public members.
pub struct TicketKey {
    pair: Ed25519KeyPair,
    x: String,
    kid: String,
}

impl TicketKey {
    /// The key of the PKCS#8 DER document `pkcs8`, as the secret `sessions.signing_key` gives
    /// it (OPS-4.1a).
    ///
    /// # Errors
    ///
    /// [`KeyRejected`] when `pkcs8` is not an Ed25519 private key.
    pub fn from_pkcs8(pkcs8: &[u8]) -> Result<Self, KeyRejected> {
        let pair = Ed25519KeyPair::from_pkcs8(pkcs8).map_err(|_| KeyRejected)?;
        let x = base64::encode_url(pair.public_key().as_ref());
        let kid = thumbprint(&x);
        Ok(Self { pair, x, kid })
    }

    /// The `kid` of the key: its RFC 7638 thumbprint in base64url.
    #[must_use]
    pub fn kid(&self) -> &str {
        &self.kid
    }

    /// The `x` member of the public key: its 32 bytes in base64url (RFC 8037).
    #[must_use]
    pub fn x(&self) -> &str {
        &self.x
    }

    /// The Ed25519 signature of `message`, 64 bytes.
    pub(crate) fn sign(&self, message: &[u8]) -> Vec<u8> {
        self.pair.sign(message).as_ref().to_vec()
    }
}

impl fmt::Debug for TicketKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TicketKey")
            .field("kid", &self.kid)
            .finish_non_exhaustive()
    }
}

/// The RFC 7638 thumbprint, with SHA-256 and in base64url, of the Ed25519 public key whose `x`
/// is `x`: the hash of `{"crv":"Ed25519","kty":"OKP","x":"<x>"}` (RFC 8037, appendix A.3).
pub(crate) fn thumbprint(x: &str) -> String {
    let members = format!(r#"{{"crv":"Ed25519","kty":"OKP","x":"{x}"}}"#);
    base64::encode_url(digest(&SHA256, members.as_bytes()).as_ref())
}

/// The public key whose `x` is `x`, or `None` when `x` is not 32 bytes in base64url.
pub(crate) fn public_key(x: &str) -> Option<Vec<u8>> {
    base64::decode_url(x).filter(|bytes| bytes.len() == PUBLIC_KEY_LENGTH)
}

/// Whether `signature` is the Ed25519 signature of `message` by the public key `public`.
pub(crate) fn verifies(public: &[u8], message: &[u8], signature: &[u8]) -> bool {
    UnparsedPublicKey::new(&ED25519, public)
        .verify(message, signature)
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ses_2_9b_the_thumbprint_of_rfc_8037_appendix_a_3() {
        assert_eq!(
            thumbprint("11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo"),
            "kPrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4k"
        );
        assert_eq!(
            public_key("11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo").map(|key| key.len()),
            Some(32)
        );
        assert_eq!(public_key("Zm9v"), None);
    }

    #[test]
    fn ses_2_3_the_key_is_refused_unless_ed25519_pkcs8() {
        assert_eq!(TicketKey::from_pkcs8(b"not a key").err(), Some(KeyRejected));
    }
}
