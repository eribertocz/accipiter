//! The work place: the only place that deletes, because Accipiter applies the expiry of its
//! objects there (OPS-2.2, OPS-2.5).
//!
//! [`WorkPlace`] is a distinct type, so that code holding the durable or seals [`Place`] cannot
//! delete: deletion exists only here, in [`WorkPlace::delete`] and through [`WorkStore`].

use std::future::Future;

use accipiter_ports::{
    ConditionalWrite, DatedEntry, DatedWorkStore, ObjectEntry, ObjectKey, ObjectStore, StoreError,
    StoredObject, Version, WorkStore,
};

use super::cap::Fill;
use super::declaration::PlaceKind;
use super::error::StorageError;
use super::interface::ObjectPlace;
use super::place::Place;
use super::store::store_error;

/// The open work place (OPS-2).
#[derive(Debug)]
pub struct WorkPlace(Place);

impl WorkPlace {
    /// The work place over `place`.
    pub(super) const fn new(place: Place) -> Self {
        Self(place)
    }

    /// The place, without its deletion.
    #[must_use]
    pub const fn place(&self) -> &Place {
        &self.0
    }

    /// Deletes the object at `key`; deleting a key with no object succeeds (OPS-2.5).
    ///
    /// # Errors
    ///
    /// [`StorageError::Unavailable`] when the place cannot be reached.
    pub async fn delete(&self, key: &ObjectKey) -> Result<(), StorageError> {
        self.0.delete_object(key).await
    }
}

impl ObjectPlace for WorkPlace {
    fn kind(&self) -> PlaceKind {
        self.0.kind()
    }

    fn fill(&self) -> Fill {
        self.0.fill()
    }

    fn write(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<Version, StorageError>> + Send {
        ObjectPlace::write(&self.0, key, bytes)
    }

    fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<ConditionalWrite, StorageError>> + Send {
        ObjectPlace::create(&self.0, key, bytes)
    }

    fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StorageError>> + Send {
        ObjectPlace::update(&self.0, key, bytes, expected)
    }

    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<StoredObject>, StorageError>> + Send {
        ObjectPlace::read(&self.0, key)
    }

    fn list(
        &self,
        prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StorageError>> + Send {
        ObjectPlace::list(&self.0, prefix)
    }
}

impl ObjectStore for WorkPlace {
    fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        ObjectStore::create(&self.0, key, bytes)
    }

    fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        ObjectStore::update(&self.0, key, bytes, expected)
    }

    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<StoredObject>, StoreError>> + Send {
        ObjectStore::read(&self.0, key)
    }

    fn list(
        &self,
        prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StoreError>> + Send {
        ObjectStore::list(&self.0, prefix)
    }
}

impl WorkStore for WorkPlace {
    async fn delete(&self, key: &ObjectKey) -> Result<(), StoreError> {
        self.0
            .delete_object(key)
            .await
            .map_err(|error| store_error(&error))
    }
}

impl DatedWorkStore for WorkPlace {
    async fn list_dated(&self, prefix: &ObjectKey) -> Result<Vec<DatedEntry>, StoreError> {
        let mut entries = Vec::new();
        let listed = self.0.each_object(Some(prefix), |object| {
            let key = ObjectKey::new(&object.key).filter(|key| key.is_under(prefix));
            // An object without its instant is left for the next listing.
            entries.extend(
                key.zip(object.written_at)
                    .map(|(key, written_at)| DatedEntry {
                        key,
                        size: object.size,
                        written_at,
                    }),
            );
        });
        listed.await.map_err(|error| store_error(&error))?;
        Ok(entries)
    }
}
