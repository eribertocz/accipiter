//! A place on the local disk: plain files under one directory (TEC-4.3, OPS-2.8 to OPS-2.10).
//!
//! A write goes to a staging file next to its target, whose name starts with `.` and so is
//! never a key. The staging file is flushed to the disk, then takes the place of the target in
//! one move: a rename, or, for "only if absent", a hard link, which fails when the target
//! exists. The directory is flushed before the write is confirmed. A reader never sees half an
//! object, and a process killed during a write leaves at most a staging file, never a partial
//! object under its name (OPS-2.10).
//!
//! A durable, seals or work place is opened [`LocalDirectory::open_locked`]: it holds an
//! exclusive lock of the operating system on `_accipiter/lock` for as long as it is open
//! (OPS-2.9), and ends the lock when it is dropped. Everything under `_accipiter/` belongs to
//! Accipiter and is never listed or read as an object.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use accipiter_ports::ObjectKey;

use super::content_tag::content_tag;

/// The start of the name of every staging file.
const STAGING_PREFIX: &str = ".accipiter-staging-";

/// The directory of Accipiter's own files in a local place: never an object (OPS-2.9).
const OWN_DIRECTORY: &str = "_accipiter";

/// The file whose lock a replica holds on a local place (OPS-2.9).
const LOCK_FILE: &str = "lock";

/// How a local write treats a file already at its name (OPS-2.3, OPS-2.10).
#[derive(Debug, Clone, Copy)]
pub(super) enum LocalWrite<'tag> {
    /// Replace any file.
    Overwrite,
    /// Only if no file is there.
    OnlyIfAbsent,
    /// Only if the file there still has the content tag given.
    OnlyIfUnchanged(&'tag str),
}

/// Why a local place could not be locked (OPS-2.9).
#[derive(Debug)]
pub(super) enum LockFailure {
    /// Another open file holds the lock: another replica uses the place.
    Held,
    /// The directory is missing, or Accipiter cannot write it.
    Unavailable,
}

/// A directory that holds the objects of one place.
#[derive(Debug)]
pub(super) struct LocalDirectory {
    root: PathBuf,
    staged: AtomicU64,
    /// Orders every move into a name in this process, so that "only if unchanged" compares
    /// and replaces with no other write in between (OPS-2.10).
    moves: Mutex<()>,
    /// The locked `_accipiter/lock`, held until the place is dropped (OPS-2.9).
    lock: Option<File>,
}

impl Drop for LocalDirectory {
    /// Ends the lock before its file is closed (OPS-2.9). The lock belongs to the open file,
    /// which a child process launched meanwhile shares until its program starts: closing the
    /// file alone would leave the lock held by that child's copy for a moment, and the same
    /// process opening the place again in that moment would find it taken. Ending the lock
    /// first ends it for every copy.
    fn drop(&mut self) {
        if let Some(lock) = &self.lock {
            let _ = lock.unlock();
        }
    }
}

impl LocalDirectory {
    /// The existing directory at `path`, without a lock: the local temporary disk, and the
    /// read-only checks of `accipiter check --connect` (ADM-2.4a).
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        let root = canonical_directory(path)?;
        Ok(Self::new(root, None))
    }

    /// The existing directory at `path`, with the exclusive lock on `_accipiter/lock` taken and
    /// held while the place is open (OPS-2.9). The lock is the operating system's: it ends with
    /// the process, so a killed replica leaves none behind.
    pub(super) fn open_locked(path: &Path) -> Result<Self, LockFailure> {
        let root = canonical_directory(path).map_err(|_| LockFailure::Unavailable)?;
        let own = root.join(OWN_DIRECTORY);
        if !own.is_dir() {
            fs::create_dir(&own).map_err(|_| LockFailure::Unavailable)?;
            sync_directory(&root).map_err(|_| LockFailure::Unavailable)?;
        }
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(own.join(LOCK_FILE))
            .map_err(|_| LockFailure::Unavailable)?;
        match lock.try_lock() {
            Ok(()) => Ok(Self::new(root, Some(lock))),
            Err(fs::TryLockError::WouldBlock) => Err(LockFailure::Held),
            Err(fs::TryLockError::Error(_)) => Err(LockFailure::Unavailable),
        }
    }

    fn new(root: PathBuf, lock: Option<File>) -> Self {
        Self {
            root,
            staged: AtomicU64::new(0),
            moves: Mutex::new(()),
            lock,
        }
    }

    /// Writes `bytes` at `key` in `mode`, flushing the file and its directory before it
    /// returns. Returns the content tag of `bytes` when the object was written, `None` when the
    /// condition did not hold.
    pub(super) fn write(
        &self,
        key: &ObjectKey,
        bytes: &[u8],
        mode: LocalWrite<'_>,
    ) -> io::Result<Option<String>> {
        if is_lock(key) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        let target = self.path_of(key);
        let parent = target.parent().unwrap_or(&self.root).to_path_buf();
        self.create_directories(&parent)?;
        let staging = self.stage(&parent, bytes)?;
        let moved = self.move_into(&staging, &target, mode);
        if fs::symlink_metadata(&staging).is_ok() {
            let _ = fs::remove_file(&staging);
        }
        let moved = moved?;
        if moved {
            sync_directory(&parent)?;
        }
        Ok(moved.then(|| content_tag(bytes)))
    }

    /// Writes `bytes` to a new staging file in `parent` and flushes it to the disk.
    fn stage(&self, parent: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
        let number = self.staged.fetch_add(1, Ordering::Relaxed);
        let staging = parent.join(format!("{STAGING_PREFIX}{}-{number}", std::process::id()));
        let written = File::create(&staging).and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        });
        if let Err(error) = written {
            let _ = fs::remove_file(&staging);
            return Err(error);
        }
        Ok(staging)
    }

    /// Moves `staging` to `target` in `mode`; `false` when the condition did not hold.
    fn move_into(&self, staging: &Path, target: &Path, mode: LocalWrite<'_>) -> io::Result<bool> {
        let _moves = self.moves.lock().unwrap_or_else(PoisonError::into_inner);
        match mode {
            LocalWrite::OnlyIfAbsent => match fs::hard_link(staging, target) {
                Ok(()) => Ok(true),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
                Err(error) => Err(error),
            },
            LocalWrite::Overwrite => fs::rename(staging, target).map(|()| true),
            LocalWrite::OnlyIfUnchanged(expected) => match read_file(target)? {
                Some(current) if content_tag(&current) == expected => {
                    fs::rename(staging, target).map(|()| true)
                }
                _ => Ok(false),
            },
        }
    }

    /// Creates every missing directory from the root down to `directory`, flushing the
    /// directory that receives each one.
    fn create_directories(&self, directory: &Path) -> io::Result<()> {
        let Ok(relative) = directory.strip_prefix(&self.root) else {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        };
        let mut current = self.root.clone();
        for segment in relative.components() {
            let next = current.join(segment);
            if !next.is_dir() {
                match fs::create_dir(&next) {
                    Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
                        return Err(error);
                    }
                    _ => sync_directory(&current)?,
                }
            }
            current = next;
        }
        Ok(())
    }

    /// The content of the object at `key`, or `None` when there is none.
    pub(super) fn read(&self, key: &ObjectKey) -> io::Result<Option<Vec<u8>>> {
        if is_own(key) {
            return Ok(None);
        }
        read_file(&self.path_of(key))
    }

    /// The size of the object at `key`, or `None` when there is none.
    pub(super) fn size(&self, key: &ObjectKey) -> io::Result<Option<u64>> {
        if is_own(key) {
            return Ok(None);
        }
        match fs::metadata(self.path_of(key)) {
            Ok(metadata) if metadata.is_file() => Ok(Some(metadata.len())),
            Ok(_) => Ok(None),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Deletes the object at `key`; deleting a key with no object succeeds.
    pub(super) fn delete(&self, key: &ObjectKey) -> io::Result<()> {
        if is_own(key) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        match fs::remove_file(self.path_of(key)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// The key text and size of every file under the directory, staging files and
    /// `_accipiter/` excepted.
    pub(super) fn list(&self) -> io::Result<Vec<(String, u64)>> {
        list_from(self.root.clone(), String::new())
    }

    /// Protects the file of `key` as OPS-2.11 states, once it is written.
    pub(super) fn protect(&self, key: &ObjectKey) -> super::protection::SealProtection {
        super::protection::protect(&self.path_of(key))
    }

    fn path_of(&self, key: &ObjectKey) -> PathBuf {
        key.as_str()
            .split('/')
            .fold(self.root.clone(), |path, segment| path.join(segment))
    }
}

/// As [`LocalDirectory::list`], of the files under `start`, whose keys begin with `prefix`.
fn list_from(start: PathBuf, prefix: String) -> io::Result<Vec<(String, u64)>> {
    let mut found = Vec::new();
    let mut pending = vec![(start, prefix)];
    while let Some((directory, prefix)) = pending.pop() {
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if name.starts_with('.') || (prefix.is_empty() && name == OWN_DIRECTORY) {
                continue;
            }
            let key = format!("{prefix}{name}");
            let file_type = entry.file_type()?;
            if file_type.is_dir() {
                pending.push((entry.path(), format!("{key}/")));
            } else if file_type.is_file() {
                found.push((key, entry.metadata()?.len()));
            }
        }
    }
    Ok(found)
}

/// The content of the object at `key` of the existing directory `root`, only read, or `None` when
/// there is none: a directory that is not a place of Accipiter (ADM-10.13).
pub(crate) fn read_from_directory(root: &Path, key: &ObjectKey) -> io::Result<Option<Vec<u8>>> {
    LocalDirectory::open(root)?.read(key)
}

/// The keys, ordered, of the files under the directory of `prefix` in the existing directory
/// `root`; none when `prefix` has no directory yet (ADM-10.13).
pub(crate) fn list_of_directory(root: &Path, prefix: &ObjectKey) -> io::Result<Vec<ObjectKey>> {
    let place = LocalDirectory::open(root)?;
    let found = match list_from(place.path_of(prefix), format!("{prefix}/")) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        found => found?,
    };
    let names = found.iter().map(|(name, _)| name.as_str());
    let mut keys: Vec<ObjectKey> = names.filter_map(ObjectKey::new).collect();
    keys.sort_unstable();
    Ok(keys)
}

/// The canonical form of `path`, which must be an existing directory.
fn canonical_directory(path: &Path) -> io::Result<PathBuf> {
    let root = fs::canonicalize(path)?;
    if !root.is_dir() {
        return Err(io::Error::from(io::ErrorKind::NotADirectory));
    }
    Ok(root)
}

/// The content of the file at `path`, or `None` when there is none.
fn read_file(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Whether `key` is under `_accipiter/`: Accipiter's own files, never read as an object.
fn is_own(key: &ObjectKey) -> bool {
    key.as_str().split('/').next() == Some(OWN_DIRECTORY)
}

/// Whether `key` names the lock file, which no write may replace (OPS-2.9).
fn is_lock(key: &ObjectKey) -> bool {
    key.as_str() == format!("{OWN_DIRECTORY}/{LOCK_FILE}")
}

/// Flushes the entries of the directory at `path` to the disk (OPS-2.10).
#[cfg(not(windows))]
fn sync_directory(path: &Path) -> io::Result<()> {
    File::open(path)?.sync_all()
}

/// Flushes the entries of the directory at `path` to the disk (OPS-2.10). Windows opens a
/// directory only with the backup semantics flag, and flushes it only through a handle that
/// may write.
#[cfg(windows)]
fn sync_directory(path: &Path) -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    /// `FILE_FLAG_BACKUP_SEMANTICS` of `CreateFileW`.
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    OpenOptions::new()
        .write(true)
        .custom_flags(BACKUP_SEMANTICS)
        .open(path)?
        .sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A new, empty directory for `test`.
    fn empty_directory(test: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "accipiter-local-lock-{}-{test}",
            std::process::id()
        ));
        if path.exists() {
            fs::remove_dir_all(&path).unwrap();
        }
        fs::create_dir_all(&path).unwrap();
        path
    }

    /// A child process launched while a place is open holds a duplicate of its lock file
    /// between its creation and the start of its program. Closing the place still ends the
    /// lock, whatever duplicate outlives it, so the same process can open the place again.
    #[test]
    fn ops_2_9_a_closed_place_leaves_no_lock_in_a_duplicate_of_its_lock_file() {
        let path = empty_directory("duplicate");
        let first = LocalDirectory::open_locked(&path).unwrap();
        let duplicate = first.lock.as_ref().unwrap().try_clone().unwrap();
        drop(first);
        let second = LocalDirectory::open_locked(&path);
        assert!(second.is_ok(), "{second:?}");
        drop(duplicate);
    }

    /// The lock still refuses a second opening while the place is open.
    #[test]
    fn ops_2_9_an_open_place_refuses_a_second_opening() {
        let path = empty_directory("second");
        let first = LocalDirectory::open_locked(&path).unwrap();
        let second = LocalDirectory::open_locked(&path);
        assert!(matches!(second, Err(LockFailure::Held)), "{second:?}");
        drop(first);
        assert!(LocalDirectory::open_locked(&path).is_ok());
    }
}
