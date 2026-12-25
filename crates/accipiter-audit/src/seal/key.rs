//! The key that signs seals and the summaries of the expiry, used for nothing else (AUD-7.2): an
//! Ed25519 key, read from the secret `audit.seal_signing_key` as the receipt key is read
//! (OPS-4.1a).

use std::fmt;
use std::sync::Arc;

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};

use crate::chain::sha256_reference;

/// The key does not read as an Ed25519 private key in PKCS#8 (OPS-4.1a). It carries nothing of
/// the key (ENG-3.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SealKeyRejected;

impl fmt::Display for SealKeyRejected {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the seal signing key is not an Ed25519 PKCS#8 key")
    }
}

impl std::error::Error for SealKeyRejected {}

/// The Ed25519 key that signs seals and summaries, with its `kid` (AUD-7.1a, AUD-9.3a). A clone
/// shares the same key.
#[derive(Clone)]
pub struct SealKey {
    pair: Arc<Ed25519KeyPair>,
    kid: String,
}

impl SealKey {
    /// The key of the PKCS#8 DER document `pkcs8`, as the secret `audit.seal_signing_key`
    /// gives it (OPS-4.1a).
    ///
    /// # Errors
    ///
    /// [`SealKeyRejected`] when `pkcs8` is not an Ed25519 private key.
    pub fn from_pkcs8(pkcs8: &[u8]) -> Result<Self, SealKeyRejected> {
        let pair = Ed25519KeyPair::from_pkcs8(pkcs8).map_err(|_| SealKeyRejected)?;
        let kid = sha256_reference(pair.public_key().as_ref());
        Ok(Self {
            pair: Arc::new(pair),
            kid,
        })
    }

    /// The `kid` of the key: `sha256:` and the 64 lower-case hexadecimal digits of the SHA-256
    /// of the 32 bytes of its public key (AUD-7.1a).
    #[must_use]
    pub fn kid(&self) -> &str {
        &self.kid
    }

    /// The 32 bytes of its public key.
    pub(crate) fn public_key(&self) -> &[u8] {
        self.pair.public_key().as_ref()
    }

    /// The Ed25519 signature of `message`, 64 bytes.
    pub(crate) fn sign(&self, message: &[u8]) -> Vec<u8> {
        self.pair.sign(message).as_ref().to_vec()
    }
}

impl fmt::Debug for SealKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SealKey")
            .field("kid", &self.kid)
            .finish_non_exhaustive()
    }
}
