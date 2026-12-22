//! The typed value of each use of a secret file (OPS-4.1a). None shows its content in `Debug`,
//! and each overwrites its bytes when it is dropped (OPS-4.2).

use std::fmt;

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair};

use super::pem;
use accipiter_contracts::base64::{Encoding, decode};

/// Overwrites `bytes` with zeros, in a way the compiler does not remove.
fn wipe(bytes: &mut [u8]) {
    bytes.fill(0);
    std::hint::black_box(bytes);
}

/// Text read from a secret file, overwritten when dropped.
pub(super) struct SecretText(String);

impl SecretText {
    /// The UTF-8 text of `bytes` without exactly one final `\n` or `\r\n`, or `None` when
    /// `bytes` is not UTF-8. The bytes are overwritten either way.
    pub(super) fn from_file(bytes: Vec<u8>) -> Option<Self> {
        let mut text = match String::from_utf8(bytes) {
            Ok(text) => Self(text),
            Err(error) => {
                wipe(&mut error.into_bytes());
                return None;
            }
        };
        let break_length = if text.0.ends_with("\r\n") {
            2
        } else {
            usize::from(text.0.ends_with('\n'))
        };
        let length = text.0.len() - break_length;
        let removed: String = text.0.split_off(length);
        drop(Self(removed));
        Some(text)
    }

    /// One line: `text` when it is not empty and holds no line break.
    fn line(text: &str) -> Option<Self> {
        (!text.is_empty() && !text.contains(['\n', '\r'])).then(|| Self(text.to_owned()))
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

impl Drop for SecretText {
    fn drop(&mut self) {
        wipe(&mut std::mem::take(&mut self.0).into_bytes());
    }
}

/// The DER bytes that come before the 32-byte private key in the PKCS#8 document of an Ed25519
/// key without attributes (RFC 8410, section 7).
const ED25519_PKCS8_PREFIX: [u8; 16] = [
    0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20,
];

/// The 32 bytes of the 64 hexadecimal digits `text`, or `None` for any other text (ADM-10.6).
fn hexadecimal(text: &str) -> Option<[u8; 32]> {
    let digits = text.as_bytes();
    let digit = |index: usize| char::from(*digits.get(index)?).to_digit(16);
    let mut key = [0; 32];
    for (index, byte) in key.iter_mut().enumerate() {
        let value = digit(2 * index)? * 16 + digit(2 * index + 1)?;
        *byte = u8::try_from(value).ok()?;
    }
    (digits.len() == 2 * key.len()).then_some(key)
}

/// An Ed25519 signing key, read from PKCS#8 PEM (OPS-4.1a) or from the 64 hexadecimal digits of
/// its private key (ADM-10.6).
///
/// It holds the checked PKCS#8 document and never signs: the one component that signs with the
/// key builds its own key pair from [`Self::pkcs8`] (RCP-1.5). The document is overwritten when
/// the value is dropped (OPS-4.2).
pub struct SigningKey {
    pkcs8: Vec<u8>,
    public_key: [u8; 32],
}

impl SigningKey {
    pub(super) fn parse(text: &SecretText) -> Option<Self> {
        let mut pkcs8 = match hexadecimal(text.as_str()) {
            Some(mut seed) => {
                let document = [ED25519_PKCS8_PREFIX.as_slice(), &seed].concat();
                wipe(&mut seed);
                document
            }
            None => pem::private_key(text.as_str())?,
        };
        let public_key = Ed25519KeyPair::from_pkcs8(&pkcs8)
            .ok()
            .and_then(|pair| <[u8; 32]>::try_from(pair.public_key().as_ref()).ok());
        if let Some(public_key) = public_key {
            Some(Self { pkcs8, public_key })
        } else {
            wipe(&mut pkcs8);
            None
        }
    }

    /// The public key of the pair, 32 bytes.
    #[must_use]
    pub fn public_key(&self) -> &[u8] {
        &self.public_key
    }

    /// The PKCS#8 DER document of the key, checked to be an Ed25519 key, for the component that
    /// signs with it.
    #[must_use]
    pub fn pkcs8(&self) -> &[u8] {
        &self.pkcs8
    }
}

impl Drop for SigningKey {
    fn drop(&mut self) {
        wipe(&mut self.pkcs8);
    }
}

impl fmt::Debug for SigningKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("SigningKey").finish_non_exhaustive()
    }
}

/// A 32-byte encryption key, read from base64url without padding (OPS-4.1a) or from 64
/// hexadecimal digits (ADM-10.6).
pub struct EncryptionKey([u8; 32]);

impl EncryptionKey {
    pub(super) fn parse(text: &SecretText) -> Option<Self> {
        if let Some(key) = hexadecimal(text.as_str()) {
            return Some(Self(key));
        }
        let mut bytes = decode(text.as_str(), Encoding::UrlUnpadded)?;
        let key = <[u8; 32]>::try_from(bytes.as_slice()).ok();
        wipe(&mut bytes);
        key.map(Self)
    }

    /// The 32 bytes of the key.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// The SHA-256 of the key: two keys with the same 32 bytes have the same fingerprint, so
    /// that they are compared without keeping a copy of either (OPS-4.3a).
    #[must_use]
    pub fn fingerprint(&self) -> [u8; 32] {
        let mut fingerprint = [0; 32];
        fingerprint.copy_from_slice(
            aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, &self.0).as_ref(),
        );
        fingerprint
    }
}

impl Drop for EncryptionKey {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

impl fmt::Debug for EncryptionKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EncryptionKey")
            .finish_non_exhaustive()
    }
}

/// The S3 credentials of a place: two lines, the access key id and the secret access key
/// (OPS-4.1a).
pub struct S3Credentials {
    access_key_id: SecretText,
    secret_access_key: SecretText,
}

impl S3Credentials {
    pub(super) fn parse(text: &SecretText) -> Option<Self> {
        let (first, second) = text.as_str().split_once('\n')?;
        Some(Self {
            access_key_id: SecretText::line(first.strip_suffix('\r').unwrap_or(first))?,
            secret_access_key: SecretText::line(second)?,
        })
    }

    /// The access key id, the first line.
    #[must_use]
    pub fn access_key_id(&self) -> &str {
        self.access_key_id.as_str()
    }

    /// The secret access key, the second line.
    #[must_use]
    pub fn secret_access_key(&self) -> &str {
        self.secret_access_key.as_str()
    }
}

impl fmt::Debug for S3Credentials {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("S3Credentials")
            .finish_non_exhaustive()
    }
}

/// A password or client secret: one line (OPS-4.1a).
pub struct Password(SecretText);

impl Password {
    pub(super) fn parse(text: &SecretText) -> Option<Self> {
        SecretText::line(text.as_str()).map(Self)
    }

    /// The password.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("Password").finish_non_exhaustive()
    }
}

/// The private key of a door's TLS: one PEM private key, PKCS#8, PKCS#1 or SEC1 (OPS-4.1a).
///
/// It holds the PEM text, checked to be one such block of valid base64, for the door, which
/// checks that it matches its certificate. The text is overwritten when the value is dropped
/// (OPS-4.2).
pub struct TlsPrivateKey(SecretText);

impl TlsPrivateKey {
    pub(super) fn parse(text: &SecretText) -> Option<Self> {
        let mut der = pem::tls_private_key(text.as_str())?;
        wipe(&mut der);
        Some(Self(SecretText(text.as_str().to_owned())))
    }

    /// The PEM text of the key, without a final line break.
    #[must_use]
    pub fn pem(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Debug for TlsPrivateKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TlsPrivateKey")
            .finish_non_exhaustive()
    }
}
