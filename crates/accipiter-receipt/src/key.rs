//! The private key that signs receipts. Only this crate holds it and signs with it (RCP-1.5),
//! and it signs nothing but receipts (RCP-4.2).

use std::fmt;

use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};

use accipiter_contracts::base64;

/// The key does not read as an Ed25519 private key in PKCS#8 (OPS-4.1a). It carries nothing of
/// the key (ENG-3.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyRejected;

impl fmt::Display for KeyRejected {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the receipt signing key is not an Ed25519 PKCS#8 key")
    }
}

impl std::error::Error for KeyRejected {}

/// The Ed25519 key that signs receipts, with its public members (RCP-4.3).
pub struct ReceiptKey {
    pair: Ed25519KeyPair,
    x: String,
    kid: String,
}

impl ReceiptKey {
    /// The key of the PKCS#8 DER document `pkcs8`, as the secret `[receipts] signing_key`
    /// gives it (OPS-4.1a).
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

    /// The `kid` of the key: its RFC 7638 thumbprint in base64url (RCP-4.3).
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

impl fmt::Debug for ReceiptKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ReceiptKey")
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

#[cfg(test)]
mod tests {
    use super::thumbprint;

    #[test]
    fn rcp_4_3_the_thumbprint_of_rfc_8037_appendix_a_3() {
        assert_eq!(
            thumbprint("11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo"),
            "kPrK_qmxVWaYVA9wwBF6Iuo3vVzz7TxHCTwXBygrS4k"
        );
    }
}
