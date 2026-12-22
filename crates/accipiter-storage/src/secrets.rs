//! The secrets directory (OPS-4.1) and the secret files (OPS-4.1a, ADM-10.5).
//!
//! A secret `secret:<name>` is the file `<name>` of the secrets directory; a secret
//! `{ file = "<path>" }` is the file at that path, whose own permissions are checked. Opening the directory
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

/// Where the content of a secret is: a file of the secrets directory, `secret:<name>` (OPS-4.1),
/// or the file at an absolute path (ADM-10.5).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretReference(Source);

/// The two forms of a [`SecretReference`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Source {
    /// The file name inside the secrets directory.
    Named(String),
    /// The absolute path of the file.
    File(String),
}

impl SecretReference {
    /// The secret `text` of the secrets directory: exactly one file name, never a path
    /// (OPS-4.1). `None` when `text` is empty, `.`, `..` or holds a path separator.
    #[must_use]
    pub fn named(text: &str) -> Option<Self> {
        if text.contains(['/', '\\']) {
            return None;
        }
        let mut components = Path::new(text).components();
        match (components.next(), components.next()) {
            (Some(Component::Normal(_)), None) => Some(Self(Source::Named(text.to_owned()))),
            _ => None,
        }
    }

    /// The secret held by the file at `path`, or `None` when `path` is not absolute (ADM-10.5).
    #[must_use]
    pub fn file(path: &str) -> Option<Self> {
        Path::new(path)
            .is_absolute()
            .then(|| Self(Source::File(path.to_owned())))
    }

    /// The name of the secret, or the path of its file, as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match &self.0 {
            Source::Named(text) | Source::File(text) => text,
        }
    }
}

/// Reads the secrets of a configuration, from the secrets directory, whose permissions were
/// checked when it was opened (OPS-4.1), and from the files named by their path (ADM-10.5).
#[derive(Debug)]
pub struct SecretReader {
    directory: Option<PathBuf>,
}

impl SecretReader {
    /// The reader over the secrets directory at `path`.
    ///
    /// # Errors
    ///
    /// [`SecretError`] with `ACC_OPS_SECRETS_PERMISSIONS`, naming the path, when the directory or
    /// an entry in it is readable by another user, or cannot be checked.
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, SecretError> {
        let path = path.into();
        permissions::check_directory(&path)?;
        Ok(Self {
            directory: Some(path),
        })
    }

    /// The reader over `secrets.directory` when it is declared; without it, only the secrets
    /// named by the path of their file can be read (ADM-10.5).
    ///
    /// # Errors
    ///
    /// As [`Self::open`].
    pub fn declared(directory: Option<&Path>) -> Result<Self, SecretError> {
        match directory {
            Some(path) => Self::open(path),
            None => Ok(Self::without_directory()),
        }
    }

    /// The reader of the secrets named by the path of their file (ADM-10.5).
    #[must_use]
    pub const fn without_directory() -> Self {
        Self { directory: None }
    }

    /// The Ed25519 signing key of the secret `name` (OPS-4.1a, ADM-10.6).
    ///
    /// # Errors
    ///
    /// [`SecretError`] with `ACC_OPS_SECRETS_PERMISSIONS` when the file became readable by
    /// another user, or `ACC_OPS_SECRET_INVALID` when it is neither a PKCS#8 PEM Ed25519
    /// key nor 64 hexadecimal digits.
    pub fn signing_key(&self, name: &SecretReference) -> Result<SigningKey, SecretError> {
        let text = self.read(name)?;
        SigningKey::parse(&text).ok_or_else(|| SecretError::invalid(name))
    }

    /// The 32-byte encryption key of the secret `name` (OPS-4.1a).
    ///
    /// # Errors
    ///
    /// As [`Self::signing_key`], for a file that is not 32 bytes in base64url without padding or in 64
    /// hexadecimal digits (ADM-10.6).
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

    /// The UTF-8 content of the file of `name`, without one final line break (OPS-4.1a). The
    /// file is private, wherever it is (OPS-4.1, ADM-10.5).
    fn read(&self, name: &SecretReference) -> Result<SecretText, SecretError> {
        let path = self
            .path_of(name)
            .ok_or_else(|| SecretError::invalid(name))?;
        let metadata = std::fs::metadata(&path).map_err(|_| SecretError::invalid(name))?;
        if !permissions::is_private(&path, &metadata) {
            return Err(SecretError::permissions(&path));
        }
        let bytes = std::fs::read(&path).map_err(|_| SecretError::invalid(name))?;
        SecretText::from_file(bytes).ok_or_else(|| SecretError::invalid(name))
    }

    /// The path of the file of `name`; `None` for a name without a secrets directory.
    fn path_of(&self, name: &SecretReference) -> Option<PathBuf> {
        match &name.0 {
            Source::Named(name) => Some(self.directory.as_ref()?.join(name)),
            Source::File(path) => Some(PathBuf::from(path)),
        }
    }
}
