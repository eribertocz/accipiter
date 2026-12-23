//! The work place as the shared tier of the cache uses it: [`SharedStore`] (CCH-3.2).
//!
//! The files of a local place are read and written by the threads that may block, so that an
//! entry of the cache never holds a thread that serves requests.

use std::fs;
use std::io;
use std::sync::Arc;

use accipiter_ports::{
    ConditionalWrite, DatedEntry, ObjectContent, ObjectKey, OpenedObject, PortFuture, SharedStore,
    StoreError, StoreRoom,
};

use super::local::{LocalDirectory, LocalWrite, is_own};
use super::place::Store;
use super::store::store_error;
use super::walk::OpenedFile;
use super::work::WorkPlace;
use crate::s3::{self, ListedObject};

/// How many times a local write begins again because a removal took the empty directory it had
/// just found.
const DIRECTORY_ATTEMPTS: u8 = 3;

impl SharedStore for WorkPlace {
    fn open<'a>(
        &'a self,
        key: &'a ObjectKey,
    ) -> PortFuture<'a, Result<Option<OpenedObject>, StoreError>> {
        Box::pin(async move {
            match &self.place().store {
                Store::S3(bucket) => {
                    let opened = bucket.open(key.as_str()).await;
                    let opened = opened.map_err(|_| StoreError::Unavailable)?;
                    Ok(opened.map(|object| OpenedObject {
                        size: object.size,
                        content: Box::new(BucketContent(object)),
                    }))
                }
                Store::Local(_) if is_own(key) => Ok(None),
                Store::Local(directory) => {
                    let path = directory.path_of(key);
                    let opened = blocking(move || OpenedFile::open(&path)).await?;
                    Ok(opened.map(|(file, size)| OpenedObject {
                        size,
                        content: Box::new(FileContent(Some(file))),
                    }))
                }
            }
        })
    }

    fn create<'a>(
        &'a self,
        key: &'a ObjectKey,
        bytes: Vec<u8>,
    ) -> PortFuture<'a, Result<bool, StoreError>> {
        Box::pin(async move {
            let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
            let reservation = self.place().cap.reserve(size, 0);
            let room = reservation.map_err(|_| StoreError::Full)?;
            self.create_in(Box::new(room), key, bytes).await
        })
    }

    fn admit(&self, bytes: u64) -> Option<Box<dyn StoreRoom>> {
        let room = self.place().cap.reserve_entry(bytes)?;
        Some(Box::new(room))
    }

    fn create_in<'a>(
        &'a self,
        room: Box<dyn StoreRoom>,
        key: &'a ObjectKey,
        bytes: Vec<u8>,
    ) -> PortFuture<'a, Result<bool, StoreError>> {
        Box::pin(async move {
            let place = self.place();
            let written = match &place.store {
                Store::S3(bucket) => {
                    let written = place.create_in_bucket(bucket, key, bytes).await;
                    let written = written.map_err(|error| store_error(&error))?;
                    matches!(written, ConditionalWrite::Written(_))
                }
                Store::Local(directory) => {
                    let (directory, key) = (Arc::clone(directory), key.clone());
                    blocking(move || create_file(&directory, &key, &bytes)).await?
                }
            };
            if written {
                room.keep();
            }
            Ok(written)
        })
    }

    fn remove<'a>(
        &'a self,
        key: &'a ObjectKey,
        size: u64,
    ) -> PortFuture<'a, Result<(), StoreError>> {
        Box::pin(async move {
            let place = self.place();
            match &place.store {
                Store::S3(bucket) => {
                    let deleted = bucket.delete(key.as_str()).await;
                    deleted.map_err(|_| StoreError::Unavailable)?;
                }
                Store::Local(directory) => {
                    let (directory, key) = (Arc::clone(directory), key.clone());
                    blocking(move || remove_file(&directory, &key)).await?;
                }
            }
            place.cap.release(size);
            Ok(())
        })
    }

    fn recount<'a>(
        &'a self,
        folders: &'a [ObjectKey],
    ) -> PortFuture<'a, Result<Vec<DatedEntry>, StoreError>> {
        Box::pin(async move {
            let place = self.place();
            let recount = place.cap.recount();
            let mut listing = Listing::new(folders);
            match &place.store {
                Store::S3(_) => {
                    let listed = place.each_object(None, |object| listing.add(&object)).await;
                    listed.map_err(|error| store_error(&error))?;
                }
                Store::Local(directory) => {
                    let directory = Arc::clone(directory);
                    let listed = blocking(move || directory.list(None)).await?;
                    for object in &listed {
                        listing.add(object);
                    }
                }
            }
            if listing.undated {
                return Err(StoreError::Unavailable);
            }
            recount.ended(listing.total);
            Ok(listing.entries)
        })
    }
}

/// What a listing of the whole place leaves: only the objects of the folders asked for are held.
struct Listing<'a> {
    folders: &'a [ObjectKey],
    entries: Vec<DatedEntry>,
    total: u64,
    /// Whether the store gave no instant for an object of the folders.
    undated: bool,
}

impl<'a> Listing<'a> {
    const fn new(folders: &'a [ObjectKey]) -> Self {
        Self {
            folders,
            entries: Vec::new(),
            total: 0,
            undated: false,
        }
    }

    fn add(&mut self, object: &ListedObject) {
        self.total = self.total.saturating_add(object.size);
        let Some(key) = ObjectKey::new(&object.key) else {
            return;
        };
        if !self.folders.iter().any(|folder| key.is_under(folder)) {
            return;
        }
        match object.written_at {
            Some(written_at) => self.entries.push(DatedEntry {
                key,
                size: object.size,
                written_at,
            }),
            None => self.undated = true,
        }
    }
}

/// The content of an object of a bucket.
struct BucketContent(s3::OpenedObject);

impl ObjectContent for BucketContent {
    fn next_part(&mut self) -> PortFuture<'_, Result<Option<Vec<u8>>, StoreError>> {
        Box::pin(async {
            let part = self.0.next_part().await;
            part.map_err(|_| StoreError::Unavailable)
        })
    }
}

/// The content of a file; `None` once it ended or a reading of it was left halfway.
struct FileContent(Option<OpenedFile>);

impl ObjectContent for FileContent {
    fn next_part(&mut self) -> PortFuture<'_, Result<Option<Vec<u8>>, StoreError>> {
        Box::pin(async {
            let Some(mut file) = self.0.take() else {
                return Ok(None);
            };
            let (part, file) = blocking(move || file.next_part().map(|part| (part, file))).await?;
            self.0 = part.is_some().then_some(file);
            Ok(part)
        })
    }
}

/// Runs `work` on a thread that may block.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> Result<T, StoreError> {
    let done = tokio::task::spawn_blocking(work).await;
    done.map_err(|_| StoreError::Unavailable)?
        .map_err(|_| StoreError::Unavailable)
}

/// Writes `bytes` at `key` if no file is there; whether it was written.
fn create_file(directory: &LocalDirectory, key: &ObjectKey, bytes: &[u8]) -> io::Result<bool> {
    let mut attempt = 1;
    loop {
        match directory.write(key, bytes, LocalWrite::OnlyIfAbsent) {
            Err(error)
                if error.kind() == io::ErrorKind::NotFound && attempt < DIRECTORY_ATTEMPTS =>
            {
                attempt += 1;
            }
            written => return written.map(|tag| tag.is_some()),
        }
    }
}

/// Deletes the file at `key` and the directories it leaves empty, except the first one: a bucket
/// has no empty folder either.
fn remove_file(directory: &LocalDirectory, key: &ObjectKey) -> io::Result<()> {
    directory.delete(key)?;
    let mut folder = key.as_str();
    while let Some((above, _)) = folder.rsplit_once('/')
        && above.contains('/')
        && let Some(above_key) = ObjectKey::new(above)
        && fs::remove_dir(directory.path_of(&above_key)).is_ok()
    {
        folder = above;
    }
    Ok(())
}
