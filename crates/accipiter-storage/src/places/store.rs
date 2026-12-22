//! The storage interface of `accipiter-ports` over a place (ENG-2.7): what the components use.

use accipiter_ports::{
    ConditionalWrite, ObjectEntry, ObjectKey, ObjectStore, StoreError, StoredObject, Version,
};

use super::error::StorageError;
use super::interface::ObjectPlace;
use super::place::Place;

/// The failure of the storage interface for a failure of the place.
///
/// A full place stays [`StoreError::Full`]. Every other failure a write, read or listing can
/// meet is the place being unreachable for the component, [`StoreError::Unavailable`]: a store
/// that stops honoring a conditional write after the start-up probe (OPS-2.3) included, since
/// the component cannot write through it.
pub(super) const fn store_error(error: &StorageError) -> StoreError {
    match error {
        StorageError::Full { .. } => StoreError::Full,
        StorageError::Declaration(_)
        | StorageError::PlacesNested { .. }
        | StorageError::Secret(_)
        | StorageError::SealsNotSeparate { .. }
        | StorageError::SealsCopyNotSeparate { .. }
        | StorageError::ConditionalWriteUnsupported { .. }
        | StorageError::LocalPlaceShared { .. }
        | StorageError::Unavailable { .. }
        | StorageError::ProbeIdentifier => StoreError::Unavailable,
    }
}

impl ObjectStore for Place {
    async fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> Result<ConditionalWrite, StoreError> {
        ObjectPlace::create(self, key, bytes)
            .await
            .map_err(|error| store_error(&error))
    }

    async fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> Result<ConditionalWrite, StoreError> {
        ObjectPlace::update(self, key, bytes, expected)
            .await
            .map_err(|error| store_error(&error))
    }

    async fn read(&self, key: &ObjectKey) -> Result<Option<StoredObject>, StoreError> {
        ObjectPlace::read(self, key)
            .await
            .map_err(|error| store_error(&error))
    }

    async fn list(&self, prefix: Option<&ObjectKey>) -> Result<Vec<ObjectEntry>, StoreError> {
        ObjectPlace::list(self, prefix)
            .await
            .map_err(|error| store_error(&error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::places::declaration::PlaceKind;

    #[test]
    fn eng_2_7_only_a_full_place_is_full_for_the_components() {
        let place = PlaceKind::Durable;
        assert_eq!(store_error(&StorageError::Full { place }), StoreError::Full);
        for error in [
            StorageError::Unavailable { place },
            StorageError::ConditionalWriteUnsupported { place },
            StorageError::ProbeIdentifier,
        ] {
            assert_eq!(store_error(&error), StoreError::Unavailable);
        }
    }
}
