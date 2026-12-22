//! The secrets directory (OPS-4.1) and its secret files (OPS-4.1a).
//!
//! A secret `secret:<name>` is the file `<name>` of the secrets directory. Opening the directory
//! checks that neither it nor any entry in it is readable by another user ([`permissions`],
//! TEC-1.7). Each use reads its file into one typed value; no value appears in `Debug`, `Display`
//! or an error, and the bytes read are overwritten once parsed (OPS-4.2, ENG-3.10).

mod base64;
mod error;
mod pem;
mod permissions;

pub(crate) use permissions::is_private;
mod values;

use std::path::{Component, Path, PathBuf};

pub use error::SecretError;
pub use values::{EncryptionKey, Password, S3Credentials, SigningKey, TlsPrivateKey};

use values::SecretText;

/// The reference to a secret: exactly one file name, never a path (OPS-4.1).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretReference(String);

impl SecretReference {
    /// The name `text`, or `None` when `text` is empty, `.`, `..` or holds a path separator.
    #[must_use]
    pub fn named(text: &str) -> Option<Self> {
        if text.contains(['/', '\\']) {
            return None;
        }
        let mut components = Path::new(text).components();
        match (components.next(), components.next()) {
            (Some(Component::Normal(_)), None) => Some(Self(text.to_owned())),
            _ => None,
        }
    }

    /// The name as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Reads secrets from the secrets directory, whose permissions were checked (OPS-4.1).
#[derive(Debug)]
pub struct SecretReader {
    path: PathBuf,
}

impl SecretReader {
    /// Opens the directory at `path`.
    ///
    /// # Errors
    ///
    /// [`SecretError`] with `ACC_OPS_SECRETS_PERMISSIONS`, naming the path, when the directory or
    /// an entry in it is readable by another user, or cannot be checked.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, SecretError> {
        let path = path.into();
        permissions::check_directory(&path)?;
        Ok(Self { path })
    }

    /// The Ed25519 signing key of the secret `name` (OPS-4.1a).
    ///
    /// # Errors
    ///
    /// [`SecretError`] with `ACC_OPS_SECRETS_PERMISSIONS` when the file became readable by
    /// another user, or `ACC_OPS_SECRET_INVALID` when it is not a PKCS#8 PEM Ed25519 key.
    pub fn signing_key(&self, name: &SecretReference) -> Result<SigningKey, SecretError> {
        let text = self.read(name)?;
        SigningKey::parse(&text).ok_or_else(|| SecretError::invalid(name))
    }

    /// The 32-byte encryption key of the secret `name` (OPS-4.1a).
    ///
    /// # Errors
    ///
    /// As [`Self::signing_key`], for a file that is not 32 bytes in base64url without padding.
    pub fn encryption_key(&self, name: &SecretReference) -> Result<EncryptionKey, SecretError> {
        let text = self.read(name)?;
        EncryptionKey::parse(&text).ok_or_else(|| SecretError::invalid(name))
    }

    /// The S3 credentials of the secret `name` (OPS-4.1a).
    ///
    /// # Errors
    ///
    /// As [`Self::signing_key`], for a file that is not two non-empty lines.
    pub fn s3_credentials(&self, name: &SecretReference) -> Result<S3Credentials, SecretError> {
        let text = self.read(name)?;
        S3Credentials::parse(&text).ok_or_else(|| SecretError::invalid(name))
    }

    /// The password or client secret of the secret `name` (OPS-4.1a).
    ///
    /// # Errors
    ///
    /// As [`Self::signing_key`], for a file that is not one non-empty line.
    pub fn password(&self, name: &SecretReference) -> Result<Password, SecretError> {
        let text = self.read(name)?;
        Password::parse(&text).ok_or_else(|| SecretError::invalid(name))
    }

    /// The private key of a door's TLS of the secret `name` (OPS-4.1a).
    ///
    /// # Errors
    ///
    /// As [`Self::signing_key`], for a file that is not one PEM private key: one block labelled
    /// `PRIVATE KEY`, `RSA PRIVATE KEY` or `EC PRIVATE KEY`.
    pub fn tls_private_key(&self, name: &SecretReference) -> Result<TlsPrivateKey, SecretError> {
        let text = self.read(name)?;
        TlsPrivateKey::parse(&text).ok_or_else(|| SecretError::invalid(name))
    }

    /// The DER bytes of the certificate of the secret `name`, one PEM block labelled
    /// `CERTIFICATE`: the certificate pinned for a time-stamp service (AUD-7.7).
    ///
    /// # Errors
    ///
    /// As [`Self::signing_key`], for a file that is not one such block.
    pub fn certificate(&self, name: &SecretReference) -> Result<Vec<u8>, SecretError> {
        let text = self.read(name)?;
        pem::certificate(text.as_str()).ok_or_else(|| SecretError::invalid(name))
    }

    /// The UTF-8 content of the file `name`, without one final line break (OPS-4.1a).
    fn read(&self, name: &SecretReference) -> Result<SecretText, SecretError> {
        let path = self.path.join(name.as_str());
        let metadata = std::fs::metadata(&path).map_err(|_| SecretError::invalid(name))?;
        if !permissions::is_private(&path, &metadata) {
            return Err(SecretError::permissions(&path));
        }
        let bytes = std::fs::read(&path).map_err(|_| SecretError::invalid(name))?;
        SecretText::from_file(bytes).ok_or_else(|| SecretError::invalid(name))
    }
}
