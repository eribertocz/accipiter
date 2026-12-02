//! The interface of a place: write, conditionally write, read and list objects (OPS-2).

use std::fmt;
use std::future::Future;

use super::cap::Fill;
use super::declaration::PlaceKind;
use super::error::StorageError;
use super::key::ObjectKey;

/// The version of a stored object, for an "only if unchanged" write (OPS-2.3): its entity tag,
/// its version identifier, or both, as the store gives them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    entity_tag: Option<String>,
    identifier: Option<String>,
}

impl Version {
    /// The version with the entity tag `entity_tag` and the version identifier `identifier`.
    #[must_use]
    pub const fn new(entity_tag: Option<String>, identifier: Option<String>) -> Self {
        Self {
            entity_tag,
            identifier,
        }
    }

    /// The entity tag.
    #[must_use]
    pub fn entity_tag(&self) -> Option<&str> {
        self.entity_tag.as_deref()
    }

    /// The version identifier.
    #[must_use]
    pub fn identifier(&self) -> Option<&str> {
        self.identifier.as_deref()
    }
}

/// The outcome of a conditional write (OPS-2.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConditionalWrite {
    /// The object was written; this is its new version.
    Written(Version),
    /// The condition did not hold: the object exists ("only if absent") or changed ("only if
    /// unchanged"). Nothing was written.
    Rejected,
}

/// An object read from a place.
#[derive(Clone, PartialEq, Eq)]
pub struct StoredObject {
    /// The content.
    pub bytes: Vec<u8>,
    /// The version, for an "only if unchanged" write.
    pub version: Version,
}

impl fmt::Debug for StoredObject {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StoredObject")
            .field("size", &self.bytes.len())
            .field("version", &self.version)
            .finish_non_exhaustive()
    }
}

/// One object of a listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectEntry {
    /// The key.
    pub key: ObjectKey,
    /// The size in bytes.
    pub size: u64,
}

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
