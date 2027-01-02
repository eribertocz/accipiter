//! The storage interface: the subset of a place that the components need (ENG-2.7, OPS-2.3).
//!
//! `accipiter-storage` implements [`ObjectStore`] for its places; a component receives an
//! `ObjectStore` and never depends on `accipiter-storage` (ENG-2.4). The interface writes only
//! with a condition ("only if absent", "only if unchanged"), reads and lists: it offers no
//! unconditional write and no deletion. Only the work place, where Accipiter applies the expiry
//! itself, offers deletion, as [`WorkStore`] (OPS-2.2, OPS-2.5): code that holds the durable or
//! seals place cannot delete. A place Accipiter only reads offers [`ReadOnlyStore`]. The expiry of
//! the audit log alone deletes in the durable place, through [`DurableExpiryStore`], a place
//! opened with its own credential (OPS-2.2, AUD-9.9). The entries that the replicas share go
//! through [`SharedStore`] (CCH-3.2).

mod error;
mod form;
mod key;
mod object;
mod shared;

use std::future::Future;

pub use error::StoreError;
pub use form::ObjectForm;
pub use key::ObjectKey;
pub use object::{ConditionalWrite, ObjectEntry, StoredObject, Version};
pub use shared::{DatedEntry, ObjectContent, OpenedObject, SharedStore, StoreRoom};

/// A place of objects, as a component uses it.
pub trait ObjectStore: Send + Sync {
    /// Writes `bytes` at `key` only if no object is there: "only if absent" (OPS-2.3).
    ///
    /// # Errors
    ///
    /// [`StoreError::Full`], with nothing written, when the place would pass its cap;
    /// [`StoreError::Unavailable`] when the place cannot be reached or cannot honor the
    /// condition.
    fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send;

    /// Writes `bytes` at `key` only if the object there is still at `expected`: "only if
    /// unchanged" (OPS-2.3).
    ///
    /// # Errors
    ///
    /// As [`Self::create`].
    fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send;

    /// The object at `key`, or `None` when there is none.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when the place cannot be reached.
    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<StoredObject>, StoreError>> + Send;

    /// Every object whose key starts with the segments of `prefix` (every object for `None`),
    /// ordered by key.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when the place cannot be reached.
    fn list(
        &self,
        prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StoreError>> + Send;
}

/// The work place: an [`ObjectStore`] that also deletes, because Accipiter applies the expiry of
/// its objects (OPS-2.2, OPS-2.5). No other place offers deletion.
pub trait WorkStore: ObjectStore {
    /// Deletes the object at `key`. Deleting a key with no object succeeds.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when the place cannot be reached.
    fn delete(&self, key: &ObjectKey) -> impl Future<Output = Result<(), StoreError>> + Send;
}

/// A [`WorkStore`] that tells when each object was last written, for the passes that remove what
/// is past its time (OPS-2.5).
pub trait DatedWorkStore: WorkStore {
    /// Every object whose key starts with the segments of `prefix`, in any order.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when the place cannot be listed.
    fn list_dated(
        &self,
        prefix: &ObjectKey,
    ) -> impl Future<Output = Result<Vec<DatedEntry>, StoreError>> + Send;
}

/// The durable place as the expiry of the audit log opens it, with the credential of
/// `[storage.durable_expiry]` (OPS-2.2, AUD-9.9): an [`ObjectStore`] that also deletes. The
/// durable place every other component holds offers no deletion.
pub trait DurableExpiryStore: ObjectStore {
    /// Deletes the object at `key`. Deleting a key with no object succeeds.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when the place cannot be reached or refuses the deletion.
    fn delete(&self, key: &ObjectKey) -> impl Future<Output = Result<(), StoreError>> + Send;
}

/// A place that is only read: the Mergus catalog, which Accipiter never writes (SES-6.6).
pub trait ReadOnlyStore: Send + Sync {
    /// The content of the object at `key`, or `None` when there is none.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when the place cannot be reached.
    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<Vec<u8>>, StoreError>> + Send;

    /// The key of every object that starts with the segments of `prefix`, ordered. A prefix under
    /// which nothing was ever written has none.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when the place cannot be reached.
    fn list(
        &self,
        prefix: &ObjectKey,
    ) -> impl Future<Output = Result<Vec<ObjectKey>, StoreError>> + Send;
}

/// A reference to a store is the store, so that a component can write through a place it does
/// not own.
impl<T: ObjectStore + ?Sized> ObjectStore for &T {
    fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        (**self).create(key, bytes)
    }

    fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StoreError>> + Send {
        (**self).update(key, bytes, expected)
    }

    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<StoredObject>, StoreError>> + Send {
        (**self).read(key)
    }

    fn list(
        &self,
        prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StoreError>> + Send {
        (**self).list(prefix)
    }
}

/// A reference to the expiry's durable place is that place.
impl<T: DurableExpiryStore + ?Sized> DurableExpiryStore for &T {
    fn delete(&self, key: &ObjectKey) -> impl Future<Output = Result<(), StoreError>> + Send {
        (**self).delete(key)
    }
}

/// A reference to a dated work place is that place.
impl<T: DatedWorkStore + ?Sized> DatedWorkStore for &T {
    fn list_dated(
        &self,
        prefix: &ObjectKey,
    ) -> impl Future<Output = Result<Vec<DatedEntry>, StoreError>> + Send {
        (**self).list_dated(prefix)
    }
}

/// A reference to the work place is the work place.
impl<T: WorkStore + ?Sized> WorkStore for &T {
    fn delete(&self, key: &ObjectKey) -> impl Future<Output = Result<(), StoreError>> + Send {
        (**self).delete(key)
    }
}
