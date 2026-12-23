//! The Mergus catalog of `[mergus]`: a bucket opened with its read-only credentials (SES-6.6), or a
//! local directory (ADM-10.13).

use std::sync::Arc;

use accipiter_ports::{Clock, ObjectKey, ReadOnlyStore, StoreError};
use accipiter_storage::mergus::{MergusCatalog, MergusDirectory};
use accipiter_storage::secrets::SecretReader;

use crate::configuration::CatalogDeclaration;
use crate::serve::ServeFailure;
use crate::serve::secrets::failure;

/// The Mergus catalog, or a catalog whose client could not be built: every read of it fails as
/// a catalog that cannot be reached, so each read of the pointer raises its alarm (SES-6.4).
pub enum Catalog {
    /// The catalog, reached through `[storage.s3]`.
    Opened(Box<MergusCatalog>),
    /// The catalog in a local directory.
    Directory(MergusDirectory),
    /// A catalog that cannot be reached.
    Unreachable,
}

impl ReadOnlyStore for Catalog {
    async fn read(&self, key: &ObjectKey) -> Result<Option<Vec<u8>>, StoreError> {
        match self {
            Self::Opened(catalog) => catalog.read(key).await,
            Self::Directory(catalog) => catalog.read(key).await,
            Self::Unreachable => Err(StoreError::Unavailable),
        }
    }

    async fn list(&self, prefix: &ObjectKey) -> Result<Vec<ObjectKey>, StoreError> {
        match self {
            Self::Opened(catalog) => catalog.list(prefix).await,
            Self::Directory(catalog) => catalog.list(prefix).await,
            Self::Unreachable => Err(StoreError::Unavailable),
        }
    }
}

/// Opens the Mergus catalog `declared`; the credentials of a bucket are read with `secrets`.
///
/// # Errors
///
/// [`ServeFailure::SecretsPermissions`] or [`ServeFailure::SecretInvalid`] when the credentials
/// cannot be read, as for every secret (OPS-4.1, OPS-4.1a).
pub fn open_catalog(
    declared: &CatalogDeclaration,
    secrets: &SecretReader,
    clock: Arc<dyn Clock>,
) -> Result<Catalog, ServeFailure> {
    let (location, credentials, endpoint) = match declared {
        CatalogDeclaration::Directory(root) => {
            return Ok(Catalog::Directory(MergusDirectory::new(root.clone())));
        }
        CatalogDeclaration::Bucket {
            location,
            credentials,
            endpoint,
        } => (location, credentials, endpoint),
    };
    let credentials = secrets
        .s3_credentials(credentials)
        .map_err(|error| failure(&error))?;
    Ok(
        match MergusCatalog::new(location.clone(), endpoint, credentials, clock) {
            Ok(catalog) => Catalog::Opened(Box::new(catalog)),
            Err(_) => Catalog::Unreachable,
        },
    )
}
