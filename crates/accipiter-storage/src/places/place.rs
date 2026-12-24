//! The place over its store: a bucket through the S3 client, or a local directory (OPS-2,
//! TEC-4.3).

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::Arc;

use accipiter_ports::{ConditionalWrite, ObjectEntry, ObjectKey, StoredObject, Version};

use super::cap::{Cap, Fill, MaxBytes};
use super::content_tag::content_tag;
use super::declaration::PlaceKind;
use super::error::StorageError;
use super::interface::ObjectPlace;
use super::local::{LocalDirectory, LocalWrite};
use super::protection::{Protections, SealProtection};
use crate::s3::{ListedObject, PutCondition, PutOutcome, S3Bucket, S3Error};

/// Where the objects of a place are kept.
#[derive(Debug)]
pub(super) enum Store {
    /// A bucket.
    S3(Box<S3Bucket>),
    /// A local directory, shared with the threads that read and write its large files.
    Local(Arc<LocalDirectory>),
}

/// An open place over its store.
#[derive(Debug)]
pub struct Place {
    pub(super) kind: PlaceKind,
    pub(super) store: Store,
    pub(super) cap: Cap,
    /// What each file written to a local seals place is protected with (OPS-2.11).
    protections: Protections,
}

/// How a write treats an object already stored at its key.
#[derive(Clone, Copy)]
enum WriteMode<'version> {
    Overwrite,
    OnlyIfAbsent,
    OnlyIfUnchanged(&'version Version),
}

impl Place {
    /// The place `kind` over `store`, with the cap `max_bytes`. It counts the objects already
    /// stored against the cap.
    pub(super) async fn open(
        kind: PlaceKind,
        store: Store,
        max_bytes: MaxBytes,
    ) -> Result<Self, StorageError> {
        let mut place = Self {
            kind,
            store,
            cap: Cap::new(max_bytes, 0),
            protections: Protections::default(),
        };
        let mut used = 0_u64;
        place
            .each_object(None, |object| used = used.saturating_add(object.size))
            .await?;
        place.cap = Cap::new(max_bytes, used);
        Ok(place)
    }

    /// Hands to `each` every object that may lie under `prefix`, or every one for `None`.
    pub(super) async fn each_object(
        &self,
        prefix: Option<&ObjectKey>,
        mut each: impl FnMut(ListedObject) + Send,
    ) -> Result<(), StorageError> {
        match &self.store {
            Store::S3(bucket) => {
                let prefix = prefix.map_or("", ObjectKey::as_str);
                let listed = bucket.list_each(prefix, each).await;
                listed.map_err(|_| self.unavailable())
            }
            Store::Local(directory) => {
                let listed = directory.list(prefix).map_err(|_| self.unavailable())?;
                listed.into_iter().for_each(&mut each);
                Ok(())
            }
        }
    }

    /// Writes `bytes` at `key` in `mode`, counting them against the cap first.
    async fn put(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        mode: WriteMode<'_>,
    ) -> Result<ConditionalWrite, StorageError> {
        let replaced = match mode {
            WriteMode::OnlyIfAbsent => 0,
            WriteMode::Overwrite | WriteMode::OnlyIfUnchanged(_) => self.size_of(key).await?,
        };
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let reservation = self
            .cap
            .reserve(size, replaced)
            .map_err(|_| StorageError::Full { place: self.kind })?;
        let outcome = match &self.store {
            Store::S3(bucket) => self.put_s3(bucket, key, bytes, mode).await?,
            Store::Local(directory) => self.put_local(directory, key, &bytes, mode)?,
        };
        if matches!(outcome, ConditionalWrite::Written(_)) {
            reservation.keep();
        }
        Ok(outcome)
    }

    /// Writes `bytes` at `key` of `bucket`, the store of this place, only if no object is there;
    /// the caller counts them.
    pub(super) async fn create_in_bucket(
        &self,
        bucket: &S3Bucket,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> Result<ConditionalWrite, StorageError> {
        self.put_s3(bucket, key, bytes, WriteMode::OnlyIfAbsent)
            .await
    }

    async fn put_s3(
        &self,
        bucket: &S3Bucket,
        key: &ObjectKey,
        bytes: Vec<u8>,
        mode: WriteMode<'_>,
    ) -> Result<ConditionalWrite, StorageError> {
        let condition = match mode {
            WriteMode::Overwrite => PutCondition::None,
            WriteMode::OnlyIfAbsent => PutCondition::IfAbsent,
            WriteMode::OnlyIfUnchanged(version) => {
                PutCondition::IfUnchanged(version.entity_tag().ok_or(self.unsupported())?)
            }
        };
        match bucket.put(key.as_str(), bytes, condition).await {
            Ok(PutOutcome::Written(tag)) => Ok(ConditionalWrite::Written(Version::new(tag, None))),
            Ok(PutOutcome::PreconditionFailed) => Ok(ConditionalWrite::Rejected),
            Err(S3Error::NotImplemented) if condition != PutCondition::None => {
                Err(self.unsupported())
            }
            Err(_) => Err(self.unavailable()),
        }
    }

    fn put_local(
        &self,
        directory: &LocalDirectory,
        key: &ObjectKey,
        bytes: &[u8],
        mode: WriteMode<'_>,
    ) -> Result<ConditionalWrite, StorageError> {
        let local = match mode {
            WriteMode::Overwrite => LocalWrite::Overwrite,
            WriteMode::OnlyIfAbsent => LocalWrite::OnlyIfAbsent,
            WriteMode::OnlyIfUnchanged(version) => {
                LocalWrite::OnlyIfUnchanged(version.entity_tag().ok_or(self.unsupported())?)
            }
        };
        match directory.write(key, bytes, local) {
            Ok(Some(tag)) => {
                if self.kind == PlaceKind::Seals {
                    self.protections.note(key.as_str(), directory.protect(key));
                }
                Ok(ConditionalWrite::Written(Version::new(Some(tag), None)))
            }
            Ok(None) => Ok(ConditionalWrite::Rejected),
            Err(_) => Err(self.unavailable()),
        }
    }

    /// The size of the object at `key`, or 0 when there is none.
    async fn size_of(&self, key: &ObjectKey) -> Result<u64, StorageError> {
        let size = match &self.store {
            Store::S3(bucket) => bucket
                .head(key.as_str())
                .await
                .map_err(|_| self.unavailable())?,
            Store::Local(directory) => directory.size(key).map_err(|_| self.unavailable())?,
        };
        Ok(size.unwrap_or(0))
    }

    async fn read_object(&self, key: &ObjectKey) -> Result<Option<StoredObject>, StorageError> {
        match &self.store {
            Store::S3(bucket) => Ok(bucket
                .get(key.as_str())
                .await
                .map_err(|_| self.unavailable())?
                .map(|object| StoredObject {
                    bytes: object.bytes,
                    version: Version::new(object.entity_tag, None),
                })),
            Store::Local(directory) => Ok(directory
                .read(key)
                .map_err(|_| self.unavailable())?
                .map(|bytes| StoredObject {
                    version: Version::new(Some(content_tag(&bytes)), None),
                    bytes,
                })),
        }
    }

    async fn list_objects(
        &self,
        prefix: Option<&ObjectKey>,
    ) -> Result<Vec<ObjectEntry>, StorageError> {
        let mut entries = Vec::new();
        self.each_object(prefix, |object| {
            let key = ObjectKey::new(&object.key);
            let key = key.filter(|key| prefix.is_none_or(|prefix| key.is_under(prefix)));
            entries.extend(key.map(|key| ObjectEntry {
                key,
                size: object.size,
            }));
        })
        .await?;
        entries.sort_by(|left, right| left.key.cmp(&right.key));
        Ok(entries)
    }

    /// Deletes the object at `key` and frees its bytes from the cap. Only the work place calls it
    /// ([`super::work::WorkPlace`], OPS-2.2).
    pub(super) async fn delete_object(&self, key: &ObjectKey) -> Result<(), StorageError> {
        let size = self.size_of(key).await?;
        match &self.store {
            Store::S3(bucket) => bucket
                .delete(key.as_str())
                .await
                .map_err(|_| self.unavailable())?,
            Store::Local(directory) => directory.delete(key).map_err(|_| self.unavailable())?,
        }
        self.cap.release(size);
        Ok(())
    }

    /// The protection each file this place wrote obtained from the operating system, by key:
    /// every object of a local seals place, which is only added to (OPS-2.11, OPS-2.2). Empty
    /// for any other place. The status reports it (ADM-6.1).
    #[must_use]
    pub fn seal_protections(&self) -> BTreeMap<String, SealProtection> {
        self.protections.all()
    }

    /// Whether the place is a bucket.
    pub(super) const fn is_object_storage(&self) -> bool {
        matches!(self.store, Store::S3(_))
    }

    pub(super) const fn unavailable(&self) -> StorageError {
        StorageError::Unavailable { place: self.kind }
    }

    const fn unsupported(&self) -> StorageError {
        StorageError::ConditionalWriteUnsupported { place: self.kind }
    }
}

impl ObjectPlace for Place {
    fn kind(&self) -> PlaceKind {
        self.kind
    }

    fn fill(&self) -> Fill {
        self.cap.fill()
    }

    async fn write(&self, key: &ObjectKey, bytes: Vec<u8>) -> Result<Version, StorageError> {
        match self.put(key, bytes, WriteMode::Overwrite).await? {
            ConditionalWrite::Written(version) => Ok(version),
            ConditionalWrite::Rejected => Err(self.unavailable()),
        }
    }

    fn create(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
    ) -> impl Future<Output = Result<ConditionalWrite, StorageError>> + Send {
        self.put(key, bytes, WriteMode::OnlyIfAbsent)
    }

    fn update(
        &self,
        key: &ObjectKey,
        bytes: Vec<u8>,
        expected: &Version,
    ) -> impl Future<Output = Result<ConditionalWrite, StorageError>> + Send {
        self.put(key, bytes, WriteMode::OnlyIfUnchanged(expected))
    }

    fn read(
        &self,
        key: &ObjectKey,
    ) -> impl Future<Output = Result<Option<StoredObject>, StorageError>> + Send {
        self.read_object(key)
    }

    fn list(
        &self,
        prefix: Option<&ObjectKey>,
    ) -> impl Future<Output = Result<Vec<ObjectEntry>, StorageError>> + Send {
        self.list_objects(prefix)
    }
}
