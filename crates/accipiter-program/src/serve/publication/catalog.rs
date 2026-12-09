//! The Mergus catalog of `[mergus]`, opened with its read-only credentials (SES-6.6).

use std::path::Path;
use std::sync::Arc;

use accipiter_ports::{Clock, ObjectKey, ReadOnlyStore, StoreError};
use accipiter_storage::mergus::MergusCatalog;
use accipiter_storage::secrets::SecretsDirectory;

use crate::configuration::MergusSettings;
use crate::serve::ServeFailure;
use crate::serve::secrets::failure;

/// The Mergus catalog, or a catalog whose client could not be built: every read of it fails as
/// a catalog that cannot be reached, so each read of the pointer raises its alarm (SES-6.4).
pub enum Catalog {
    /// The catalog, reached through `[storage.s3]`.
    Opened(Box<MergusCatalog>),
    /// A catalog that cannot be reached.
    Unreachable,
}

impl ReadOnlyStore for Catalog {
    async fn read(&self, key: &ObjectKey) -> Result<Option<Vec<u8>>, StoreError> {
        match self {
            Self::Opened(catalog) => catalog.read(key).await,
            Self::Unreachable => Err(StoreError::Unavailable),
        }
    }
}

/// Opens the Mergus catalog of `mergus`, with its credentials read from `secrets_directory`.
///
/// # Errors
///
/// [`ServeFailure::SecretsPermissions`] or [`ServeFailure::SecretInvalid`] when the credentials
/// cannot be read from the secrets directory, as for every secret (OPS-4.1, OPS-4.1a).
pub fn open_catalog(
    mergus: &MergusSettings,
    secrets_directory: Option<&Path>,
    clock: Arc<dyn Clock>,
) -> Result<Catalog, ServeFailure> {
    let directory = secrets_directory.ok_or(ServeFailure::SecretInvalid)?;
    let secrets = SecretsDirectory::open(directory).map_err(|error| failure(&error))?;
    let credentials = secrets
        .s3_credentials(&mergus.credentials)
        .map_err(|error| failure(&error))?;
    Ok(
        match MergusCatalog::new(
            mergus.location.clone(),
            &mergus.endpoint,
            credentials,
            clock,
        ) {
            Ok(catalog) => Catalog::Opened(Box::new(catalog)),
            Err(_) => Catalog::Unreachable,
        },
    )
}
