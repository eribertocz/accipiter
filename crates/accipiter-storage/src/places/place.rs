//! The place over an `object_store` store: a bucket or a local directory (OPS-2).

use std::future::Future;
use std::sync::Arc;

use object_store::path::Path;
use object_store::{
    Error as StoreError, ObjectMeta, ObjectStore, ObjectStoreExt, PutMode, PutOptions, PutPayload,
    UpdateVersion,
};

use super::cap::{Cap, Fill, MaxBytes};
use super::declaration::PlaceKind;
use super::error::StorageError;
use super::interface::{ConditionalWrite, ObjectEntry, ObjectPlace, StoredObject, Version};
use super::key::ObjectKey;

/// An open place over a store, rooted at the root of the store.
#[derive(Debug)]
pub struct Place {
    kind: PlaceKind,
    store: Arc<dyn ObjectStore>,
    cap: Cap,
}

/// How a write treats an object already stored at its key.
enum WriteMode<'version> {
    Overwrite,
    OnlyIfAbsent,
    OnlyIfUnchanged(&'version Version),
}

impl Place {
    /// The place `kind` over `store`, with the cap `max_bytes`. It counts the objects already
    /// stored against the cap.
    ///
    /// # Errors
    ///
    /// [`StorageError::Unavailable`] when the store cannot be listed.
    pub async fn over_store(
        kind: PlaceKind,
        store: Arc<dyn ObjectStore>,
        max_bytes: MaxBytes,
    ) -> Result<Self, StorageError> {
        let mut place = Self {
            kind,
            store,
            cap: Cap::new(max_bytes, 0),
        };
        let used = place
            .metadata(None)
            .await?
            .iter()
            .fold(0_u64, |total, meta| total.saturating_add(meta.size));
        place.cap = Cap::new(max_bytes, used);
        Ok(place)
    }

    /// The metadata of every object under `prefix`, walking the common prefixes.
    async fn metadata(&self, prefix: Option<&Path>) -> Result<Vec<ObjectMeta>, StorageError> {
        let mut pending = vec![prefix.cloned()];
        let mut objects = Vec::new();
        while let Some(prefix) = pending.pop() {
            let listing = self
                .store
                .list_with_delimiter(prefix.as_ref())
                .await
                .map_err(|_| self.unavailable())?;
            objects.extend(listing.objects);
            pending.extend(listing.common_prefixes.into_iter().map(Some));
        }
        Ok(objects)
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
        let conditional = !matches!(mode, WriteMode::Overwrite);
        let put_mode = match mode {
            WriteMode::Overwrite => PutMode::Overwrite,
            WriteMode::OnlyIfAbsent => PutMode::Create,
            WriteMode::OnlyIfUnchanged(version) => PutMode::Update(UpdateVersion {
                e_tag: version.entity_tag().map(str::to_owned),
                version: version.identifier().map(str::to_owned),
            }),
        };
        let outcome = self
            .store
            .put_opts(
                key.path(),
                PutPayload::from(bytes),
                PutOptions::from(put_mode),
            )
            .await;
        match outcome {
            Ok(result) => {
                reservation.keep();
                Ok(ConditionalWrite::Written(Version::new(
                    result.e_tag,
                    result.version,
                )))
            }
            Err(
                StoreError::AlreadyExists { .. }
                | StoreError::Precondition { .. }
                | StoreError::NotFound { .. },
            ) if conditional => Ok(ConditionalWrite::Rejected),
            Err(StoreError::NotImplemented { .. } | StoreError::NotSupported { .. })
                if conditional =>
            {
                Err(StorageError::ConditionalWriteUnsupported { place: self.kind })
            }
            Err(_) => Err(self.unavailable()),
        }
    }

    /// The size of the object at `key`, or 0 when there is none.
    async fn size_of(&self, key: &ObjectKey) -> Result<u64, StorageError> {
        match self.store.head(key.path()).await {
            Ok(meta) => Ok(meta.size),
            Err(StoreError::NotFound { .. }) => Ok(0),
            Err(_) => Err(self.unavailable()),
        }
    }

    async fn read_object(&self, key: &ObjectKey) -> Result<Option<StoredObject>, StorageError> {
        let result = match self.store.get(key.path()).await {
            Ok(result) => result,
            Err(StoreError::NotFound { .. }) => return Ok(None),
            Err(_) => return Err(self.unavailable()),
        };
        let version = Version::new(result.meta.e_tag.clone(), result.meta.version.clone());
        let bytes = result.bytes().await.map_err(|_| self.unavailable())?;
        Ok(Some(StoredObject {
            bytes: bytes.to_vec(),
            version,
        }))
    }

    async fn list_objects(
        &self,
        prefix: Option<&ObjectKey>,
    ) -> Result<Vec<ObjectEntry>, StorageError> {
        let mut entries: Vec<ObjectEntry> = self
            .metadata(prefix.map(ObjectKey::path))
            .await?
            .into_iter()
            .filter_map(|meta| {
                ObjectKey::from_path(&meta.location).map(|key| ObjectEntry {
                    key,
                    size: meta.size,
                })
            })
            .collect();
        entries.sort_by(|left, right| left.key.cmp(&right.key));
        Ok(entries)
    }

    const fn unavailable(&self) -> StorageError {
        StorageError::Unavailable { place: self.kind }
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
