//! A place on the local disk: plain files under one directory (TEC-4.3).
//!
//! A write goes to a staging file next to its target, whose name starts with `.` and so is
//! never a key, then takes the place of the target: by renaming it, or, for "only if absent",
//! by linking it, which fails when the target exists. A reader never sees half an object.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use accipiter_ports::ObjectKey;

/// The start of the name of every staging file.
const STAGING_PREFIX: &str = ".accipiter-staging-";

/// A directory that holds the objects of one place.
#[derive(Debug)]
pub(super) struct LocalDirectory {
    root: PathBuf,
    staged: AtomicU64,
}

impl LocalDirectory {
    /// The existing directory at `path`.
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        let root = fs::canonicalize(path)?;
        if !root.is_dir() {
            return Err(io::Error::from(io::ErrorKind::NotADirectory));
        }
        Ok(Self {
            root,
            staged: AtomicU64::new(0),
        })
    }

    /// Writes `bytes` at `key`, replacing any object there, or only if there is none when
    /// `only_if_absent`. Returns whether the object was written.
    pub(super) fn write(
        &self,
        key: &ObjectKey,
        bytes: &[u8],
        only_if_absent: bool,
    ) -> io::Result<bool> {
        let target = self.path_of(key);
        let parent = target.parent().unwrap_or(&self.root);
        fs::create_dir_all(parent)?;
        let number = self.staged.fetch_add(1, Ordering::Relaxed);
        let staging = parent.join(format!("{STAGING_PREFIX}{}-{number}", std::process::id()));
        fs::write(&staging, bytes)?;
        let outcome = if only_if_absent {
            match fs::hard_link(&staging, &target) {
                Ok(()) => Ok(true),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
                Err(error) => Err(error),
            }
        } else {
            fs::rename(&staging, &target).map(|()| true)
        };
        if only_if_absent || outcome.is_err() {
            let _ = fs::remove_file(&staging);
        }
        outcome
    }

    /// The content of the object at `key`, or `None` when there is none.
    pub(super) fn read(&self, key: &ObjectKey) -> io::Result<Option<Vec<u8>>> {
        match fs::read(self.path_of(key)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// The size of the object at `key`, or `None` when there is none.
    pub(super) fn size(&self, key: &ObjectKey) -> io::Result<Option<u64>> {
        match fs::metadata(self.path_of(key)) {
            Ok(metadata) if metadata.is_file() => Ok(Some(metadata.len())),
            Ok(_) => Ok(None),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Deletes the object at `key`; deleting a key with no object succeeds.
    pub(super) fn delete(&self, key: &ObjectKey) -> io::Result<()> {
        match fs::remove_file(self.path_of(key)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// The key text and size of every file under the directory, staging files excepted.
    pub(super) fn list(&self) -> io::Result<Vec<(String, u64)>> {
        let mut found = Vec::new();
        let mut pending = vec![(self.root.clone(), String::new())];
        while let Some((directory, prefix)) = pending.pop() {
            for entry in fs::read_dir(&directory)? {
                let entry = entry?;
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if name.starts_with('.') {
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

    fn path_of(&self, key: &ObjectKey) -> PathBuf {
        key.as_str()
            .split('/')
            .fold(self.root.clone(), |path, segment| path.join(segment))
    }
}
