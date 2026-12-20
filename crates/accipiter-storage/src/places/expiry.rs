//! The durable place as the expiry of the audit log opens it (OPS-2.2, AUD-9.9): on object
//! storage, the durable bucket reached with the credential of `[storage.durable_expiry]`; on a
//! local directory, the same directory, since the process deletes as it writes.
//!
//! [`ExpiryPlace`] is a distinct type, so that code holding the durable [`Place`] cannot delete:
//! deletion in the durable place exists only here, through [`DurableExpiryStore`].

use std::future::Future;

use accipiter_ports::{
    ConditionalWrite, DurableExpiryStore, ObjectEntry, ObjectKey, ObjectStore, StoreError,
    StoredObject, Version,
};

use super::place::Place;
use super::store::store_error;

/// The durable place opened for the expiry of the audit log.
#[derive(Debug)]
pub struct ExpiryPlace(Place);

impl ExpiryPlace {
    /// The expiry's place over `place`, opened with the expiry's credential.
    pub(super) const fn new(place: Place) -> Self {
        Self(place)
    }
}

impl ObjectStore for ExpiryPlace {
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

impl DurableExpiryStore for ExpiryPlace {
    async fn delete(&self, key: &ObjectKey) -> Result<(), StoreError> {
        self.0
            .delete_object(key)
            .await
            .map_err(|error| store_error(&error))
    }
}
