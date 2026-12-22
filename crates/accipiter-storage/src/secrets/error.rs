//! The failures of the secrets directory: they name a path or a secret, never a content.

use std::fmt;
use std::path::{Path, PathBuf};

use accipiter_contracts::codes::StartupCode;

use super::SecretReference;

/// A failure that stops Accipiter from starting (OPS-4.1, OPS-4.1a).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretError {
    /// `ACC_OPS_SECRETS_PERMISSIONS`: the path is readable by another user, or cannot be checked.
    Permissions {
        /// The directory or entry at fault.
        path: PathBuf,
    },
    /// `ACC_OPS_SECRET_INVALID`: the file of the secret does not have the form of its use.
    Invalid {
        /// The secret at fault.
        name: SecretReference,
    },
}

impl SecretError {
    pub(super) fn permissions(path: &Path) -> Self {
        Self::Permissions {
            path: path.to_path_buf(),
        }
    }

    pub(super) fn invalid(name: &SecretReference) -> Self {
        Self::Invalid { name: name.clone() }
    }

    /// The code of the failure.
    #[must_use]
    pub const fn code(&self) -> StartupCode {
        match self {
            Self::Permissions { .. } => StartupCode::OpsSecretsPermissions,
            Self::Invalid { .. } => StartupCode::OpsSecretInvalid,
        }
    }
}

impl fmt::Display for SecretError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = self.code().message();
        match self {
            Self::Permissions { path } => write!(formatter, "{message} Path: {}", path.display()),
            Self::Invalid { name } => write!(formatter, "{message} Secret: {}", name.as_str()),
        }
    }
}

impl std::error::Error for SecretError {}
