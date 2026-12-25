//! The work place as the tier the replicas share uses it (CCH-3.2): objects whose size is known
//! before their content is read, and listings with the instant of the last writing (CCH-5.4).
//!
//! It is apart from [`super::WorkStore`], whose users read an object whole and need neither: an
//! entry of the cache may be large, and its reader stops waiting by itself (CCH-3.5).

use super::{ObjectKey, StoreError};
use crate::{PortFuture, UtcTimestamp};

/// One object of a listing, with when it was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DatedEntry {
    /// The key.
    pub key: ObjectKey,
    /// The size in bytes.
    pub size: u64,
    /// The instant the store gives for its last writing.
    pub written_at: UtcTimestamp,
}

/// An object whose reading began: the store answered, and nothing of its content was read.
pub struct OpenedObject {
    /// The size of its content.
    pub size: u64,
    /// Its content.
    pub content: Box<dyn ObjectContent>,
}

/// The content of an object, read part by part. Dropping it stops the reading.
pub trait ObjectContent: Send {
    /// The next part, never empty, or `None` after the last one. The parts have together at most
    /// the size of the object.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when the rest cannot be read.
    fn next_part(&mut self) -> PortFuture<'_, Result<Option<Vec<u8>>, StoreError>>;
}

/// The room of one object in the place, taken before its writing. Dropping it gives the room back.
pub trait StoreRoom: Send {
    /// The object was written: its room is taken for good.
    fn keep(self: Box<Self>);
}

/// The work place, for the entries of the cache. No wait of it holds the thread that asks.
pub trait SharedStore: Send + Sync {
    /// Begins to read the object at `key`, or `None` when there is none.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when the place cannot be reached.
    fn open<'a>(
        &'a self,
        key: &'a ObjectKey,
    ) -> PortFuture<'a, Result<Option<OpenedObject>, StoreError>>;

    /// Writes `bytes` at `key` only if no object is there (OPS-2.3); whether it was written.
    ///
    /// # Errors
    ///
    /// [`StoreError::Full`], with nothing written, when the place would pass its cap;
    /// [`StoreError::Unavailable`] when the place cannot be reached.
    fn create<'a>(
        &'a self,
        key: &'a ObjectKey,
        bytes: Vec<u8>,
    ) -> PortFuture<'a, Result<bool, StoreError>>;

    /// Takes the room of an entry of `bytes` bytes, or `None` when the place, with everything that
    /// is being written there, would then hold more than 80 % of its cap: the rest is for the
    /// closed sessions (CCH-5.4b, OPS-2.6).
    fn admit(&self, bytes: u64) -> Option<Box<dyn StoreRoom>>;

    /// As [`Self::create`], in `room`, which [`Self::admit`] gave for the size of `bytes`.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when the place cannot be reached.
    fn create_in<'a>(
        &'a self,
        room: Box<dyn StoreRoom>,
        key: &'a ObjectKey,
        bytes: Vec<u8>,
    ) -> PortFuture<'a, Result<bool, StoreError>>;

    /// Deletes the object at `key`, of `size` bytes, without asking the store for it first
    /// (CCH-5.5). Deleting a key with no object succeeds.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when the place cannot be reached.
    fn remove<'a>(
        &'a self,
        key: &'a ObjectKey,
        size: u64,
    ) -> PortFuture<'a, Result<(), StoreError>>;

    /// Lists the whole place, sets the bytes it counts from what the store holds, because other
    /// replicas write and delete there too (CCH-5.4b), and gives the objects under `folders`.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when the place cannot be listed; the count stays as it was.
    fn recount<'a>(
        &'a self,
        folders: &'a [ObjectKey],
    ) -> PortFuture<'a, Result<Vec<DatedEntry>, StoreError>>;
}

impl<T: SharedStore + ?Sized> SharedStore for &T {
    fn open<'a>(
        &'a self,
        key: &'a ObjectKey,
    ) -> PortFuture<'a, Result<Option<OpenedObject>, StoreError>> {
        (**self).open(key)
    }

    fn create<'a>(
        &'a self,
        key: &'a ObjectKey,
        bytes: Vec<u8>,
    ) -> PortFuture<'a, Result<bool, StoreError>> {
        (**self).create(key, bytes)
    }

    fn admit(&self, bytes: u64) -> Option<Box<dyn StoreRoom>> {
        (**self).admit(bytes)
    }

    fn create_in<'a>(
        &'a self,
        room: Box<dyn StoreRoom>,
        key: &'a ObjectKey,
        bytes: Vec<u8>,
    ) -> PortFuture<'a, Result<bool, StoreError>> {
        (**self).create_in(room, key, bytes)
    }

    fn remove<'a>(
        &'a self,
        key: &'a ObjectKey,
        size: u64,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        (**self).remove(key, size)
    }

    fn recount<'a>(
        &'a self,
        folders: &'a [ObjectKey],
    ) -> PortFuture<'a, Result<Vec<DatedEntry>, StoreError>> {
        (**self).recount(folders)
    }
}
