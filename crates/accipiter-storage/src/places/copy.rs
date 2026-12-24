//! Opening the copy of a place, a local directory checked apart from the installation
//! (ADM-10.9).

use std::path::Path;
use std::sync::Arc;

use super::cap::MaxBytes;
use super::declaration::PlaceKind;
use super::error::StorageError;
use super::local::LocalDirectory;
use super::place::{Place, Store};

/// Opens the copy of the place `kind` in `directory`, to be read only: it takes no lock and
/// writes nothing.
///
/// # Errors
///
/// [`StorageError::Unavailable`] when the directory is missing or cannot be listed.
pub async fn open_place_copy(kind: PlaceKind, directory: &Path) -> Result<Place, StorageError> {
    let unavailable = || StorageError::Unavailable { place: kind };
    let local = LocalDirectory::open(directory).map_err(|_| unavailable())?;
    let no_cap = MaxBytes::new(u64::MAX).ok_or_else(unavailable)?;
    Place::open(kind, Store::Local(Arc::new(local)), no_cap).await
}
