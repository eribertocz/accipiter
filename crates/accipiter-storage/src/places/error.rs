//! The failures of the places. They name a place, never a credential, a key or a content, and
//! never carry a message of the store (ENG-3.10).

use std::fmt;

use accipiter_contracts::codes::{ErrorCode, StartupCode};

use crate::secrets::SecretError;

use super::declaration::{DeclarationFault, PlaceKind};

/// The code of a [`StorageError`]: a code a client may receive, or one that stops the start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageCode {
    /// A code a client may receive.
    Client(ErrorCode),
    /// A code that stops Accipiter from starting.
    Startup(StartupCode),
}

impl StorageCode {
    /// The text of the code, as the registry writes it.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::Client(code) => code.text(),
            Self::Startup(code) => code.text(),
        }
    }

    /// The fixed English message of the code (ERR-1.5, ERR-1.10).
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::Client(code) => code.message(),
            Self::Startup(code) => code.message(),
        }
    }
}

/// What the seals place, or its copy, shares with another place (OPS-2.1, OPS-2.12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shared {
    /// The same bucket.
    Bucket,
    /// The same local directory, or one inside the other.
    Directory,
    /// The same credentials: the same secret or the same access key.
    Credentials,
}

impl fmt::Display for Shared {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Bucket => "bucket",
            Self::Directory => "directory",
            Self::Credentials => "credentials",
        })
    }
}

/// A failure of a place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageError {
    /// `ACC_ADM_CONFIG_INVALID`: the declaration of the places cannot be opened.
    Declaration(DeclarationFault),
    /// `ACC_ADM_CONFIG_INVALID`: the directory of a local place is inside that of another
    /// place, other than the seals place, which has its own code (OPS-2.8).
    PlacesNested {
        /// The place declared first, in the order durable, work.
        first: PlaceKind,
        /// The other place.
        second: PlaceKind,
    },
    /// `ACC_OPS_SECRET_INVALID` or `ACC_OPS_SECRETS_PERMISSIONS`: the credentials of a place.
    Secret(SecretError),
    /// `ACC_OPS_SEALS_NOT_SEPARATE`: the seals place shares something with another (OPS-2.1).
    SealsNotSeparate {
        /// The other place.
        other: PlaceKind,
        /// What they share.
        shared: Shared,
    },
    /// `ACC_OPS_SEALS_NOT_SEPARATE`: the copy of the seals shares something with another place
    /// (OPS-2.12).
    SealsCopyNotSeparate {
        /// The other place.
        other: PlaceKind,
        /// What they share.
        shared: Shared,
    },
    /// `ACC_OPS_CONDITIONAL_WRITE_UNSUPPORTED`: the place does not honor a conditional write
    /// (OPS-2.3).
    ConditionalWriteUnsupported {
        /// The place.
        place: PlaceKind,
    },
    /// `ACC_OPS_LOCAL_PLACE_SHARED`: a local place would serve more than one replica: more
    /// than one is expected, or another process holds its lock (OPS-2.9).
    LocalPlaceShared {
        /// The place.
        place: PlaceKind,
    },
    /// `ACC_OPS_STORAGE_UNAVAILABLE`: the place cannot be reached (OPS-2).
    Unavailable {
        /// The place.
        place: PlaceKind,
    },
    /// `ACC_OPS_STORAGE_FULL`: the write would pass the cap of the place (OPS-2.6).
    Full {
        /// The place.
        place: PlaceKind,
    },
    /// `ACC_INTERNAL`: the identifier of the start-up probe could not be generated (ERR-1.9).
    ProbeIdentifier,
}

impl StorageError {
    /// The code of the failure.
    #[must_use]
    pub const fn code(&self) -> StorageCode {
        match self {
            Self::Declaration(_) | Self::PlacesNested { .. } => {
                StorageCode::Client(ErrorCode::AdmConfigInvalid)
            }
            Self::Secret(error) => StorageCode::Startup(error.code()),
            Self::SealsNotSeparate { .. } | Self::SealsCopyNotSeparate { .. } => {
                StorageCode::Startup(StartupCode::OpsSealsNotSeparate)
            }
            Self::ConditionalWriteUnsupported { .. } => {
                StorageCode::Startup(StartupCode::OpsConditionalWriteUnsupported)
            }
            Self::LocalPlaceShared { .. } => StorageCode::Startup(StartupCode::OpsLocalPlaceShared),
            Self::Unavailable { .. } => StorageCode::Client(ErrorCode::OpsStorageUnavailable),
            Self::Full { .. } => StorageCode::Client(ErrorCode::OpsStorageFull),
            Self::ProbeIdentifier => StorageCode::Client(ErrorCode::Internal),
        }
    }
}

impl fmt::Display for StorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = self.code().message();
        match self {
            Self::Declaration(fault) => write!(formatter, "{message} {fault}."),
            Self::PlacesNested { first, second } => write!(
                formatter,
                "{message} The directories of {first} and {second} are one inside the other."
            ),
            Self::Secret(error) => write!(formatter, "{error}"),
            Self::SealsNotSeparate { other, shared } => {
                write!(formatter, "{message} Shared with {other}: {shared}.")
            }
            Self::SealsCopyNotSeparate { other, shared } => write!(
                formatter,
                "{message} The copy of the seals shares with {other}: {shared}."
            ),
            Self::ConditionalWriteUnsupported { place }
            | Self::LocalPlaceShared { place }
            | Self::Unavailable { place }
            | Self::Full { place } => write!(formatter, "{message} Place: {place}."),
            Self::ProbeIdentifier => formatter.write_str(message),
        }
    }
}

impl std::error::Error for StorageError {}

impl From<SecretError> for StorageError {
    fn from(error: SecretError) -> Self {
        Self::Secret(error)
    }
}
