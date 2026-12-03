//! The interface of a place: write, conditionally write, read and list objects (OPS-2).

use std::future::Future;

use accipiter_ports::{ConditionalWrite, ObjectEntry, ObjectKey, StoredObject, Version};

use super::cap::Fill;
use super::declaration::PlaceKind;
use super::error::StorageError;

/// A place (OPS-2). Every key is relative to its root, so nothing is written outside it
/// (OPS-2.7), and every write counts against its cap (OPS-2.6).
pub trait ObjectPlace: Send + Sync {
    /// Which place this is.
    fn kind(&self) -> PlaceKind;

    /// How full the place is, for the `storage_near_full` alarm (OPS-2.6).
    fn fill(&self) -> Fill;

    /// Writes `bytes` at `key`, replacing any object there.
    ///
    /// # Errors
    ///
    /// [`StorageError::Full`], with nothing written, when the place would pass its cap;
    /// [`StorageError::Unavailable`] when the place cannot be reached.
    fn write(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<Version, StorageError>> + Send;

    /// Writes `bytes` at `key` only if no object is there: "only if absent" (OPS-2.3).
    ///
    /// # Errors
    ///
    /// As [`Self::write`], and [`StorageError::ConditionalWriteUnsupported`] when the store
    /// offers no such write.
    fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<ConditionalWrite, StorageError>> + Send;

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
    ) -> impl Future<Output = Result<ConditionalWrite, StorageError>> + Send;

    /// The object at `key`, or `None` when there is none.
    ///
    /// # Errors
    ///
    /// [`StorageError::Unavailable`] when the place cannot be reached.
    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<StoredObject>, StorageError>> + Send;

    /// Every object whose key starts with the segments of `prefix` (every object for `None`),
    /// ordered by key.
    ///
    /// # Errors
    ///
    /// [`StorageError::Unavailable`] when the place cannot be reached.
    fn list(
        &self,
        prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StorageError>> + Send;
}
