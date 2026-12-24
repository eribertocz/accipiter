//! The listing of a local place, and the reading of one of its files part by part.

use std::fs::{self, File};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use accipiter_ports::{ObjectKey, UtcTimestamp};

use super::local::{LocalDirectory, OWN_DIRECTORY, STAGING_PREFIX, is_own};
use crate::s3::ListedObject;

impl LocalDirectory {
    /// Every file whose key is `prefix` or lies under it, all of them for `None`; staging files
    /// and `_accipiter/` excepted. Only the directory of `prefix` is walked. A file or directory
    /// that is deleted meanwhile is not an error; a place whose own directory is gone is.
    pub(super) fn list(&self, prefix: Option<&ObjectKey>) -> io::Result<Vec<ListedObject>> {
        fs::read_dir(&self.root)?;
        let mut found = Vec::new();
        let mut pending: Vec<(PathBuf, String)> = match prefix {
            None => vec![(self.root.clone(), String::new())],
            Some(prefix) if is_own(prefix) => Vec::new(),
            Some(prefix) => {
                let path = self.path_of(prefix);
                found.extend(listed(&path, prefix.as_str().to_owned())?);
                vec![(path, format!("{prefix}/"))]
            }
        };
        while let Some((directory, above)) = pending.pop() {
            for entry in entries(&directory)? {
                let entry = entry?;
                let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if name.starts_with('.') || (above.is_empty() && name == OWN_DIRECTORY) {
                    continue;
                }
                let key = format!("{above}{name}");
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    pending.push((entry.path(), format!("{key}/")));
                } else if kind.is_file() {
                    found.extend(listed(&entry.path(), key)?);
                }
            }
        }
        Ok(found)
    }

    /// Deletes the staging files of a process that was killed while it wrote, which no key names
    /// and no count holds (OPS-2.6). Only for a place whose lock is held: nobody else writes there.
    pub(super) fn delete_staging(&self) -> io::Result<()> {
        let mut pending = vec![self.root.clone()];
        while let Some(directory) = pending.pop() {
            for entry in entries(&directory)? {
                let entry = entry?;
                let kind = entry.file_type()?;
                let name = entry.file_name();
                let staging = name
                    .to_str()
                    .is_some_and(|name| name.starts_with(STAGING_PREFIX));
                if kind.is_dir() {
                    pending.push(entry.path());
                } else if kind.is_file() && staging {
                    fs::remove_file(entry.path())?;
                }
            }
        }
        Ok(())
    }
}

/// The entries of `directory`; none when it is not a directory or is gone.
fn entries(directory: &Path) -> io::Result<impl Iterator<Item = io::Result<fs::DirEntry>>> {
    let read = match fs::read_dir(directory) {
        Ok(read) => Some(read),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            None
        }
        Err(error) => return Err(error),
    };
    Ok(read.into_iter().flatten())
}

/// The file at `path` as the object `key`; `None` when it is not a file or is gone.
fn listed(path: &Path, key: String) -> io::Result<Option<ListedObject>> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(Some(ListedObject {
            key,
            size: metadata.len(),
            written_at: metadata.modified().ok().map(UtcTimestamp::from),
        })),
        Ok(_) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The bytes of one part of a file.
const PART: u64 = 1 << 20;

/// A file read part by part, up to the size it had when it was opened.
#[derive(Debug)]
pub(super) struct OpenedFile {
    file: File,
    left: u64,
}

impl OpenedFile {
    /// The file at `path` and its size, or `None` when there is none.
    pub(super) fn open(path: &Path) -> io::Result<Option<(Self, u64)>> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let metadata = file.metadata()?;
        if !metadata.is_file() {
            return Ok(None);
        }
        let left = metadata.len();
        Ok(Some((Self { file, left }, left)))
    }

    /// The next part, or `None` after the last one.
    pub(super) fn next_part(&mut self) -> io::Result<Option<Vec<u8>>> {
        let wanted = self.left.min(PART);
        let mut part = Vec::with_capacity(usize::try_from(wanted).unwrap_or_default());
        let read = (&mut self.file).take(wanted).read_to_end(&mut part)?;
        if u64::try_from(read).unwrap_or(u64::MAX) < wanted {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        }
        self.left -= wanted;
        Ok((!part.is_empty()).then_some(part))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The directory is opened without its lock, whose open file could stop Windows from
    /// deleting it.
    #[test]
    fn cch_3_5_a_directory_that_is_gone_is_an_error_and_not_an_empty_place() {
        let name = format!("accipiter-walk-gone-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(path.join("cache")).unwrap();
        fs::write(path.join("cache/k"), [1; 30]).unwrap();
        let directory = LocalDirectory::open(&path).unwrap();
        let listed = directory.list(None).unwrap();
        assert_eq!((listed[0].key.as_str(), listed[0].size), ("cache/k", 30));
        fs::remove_dir_all(&path).unwrap();
        assert!(directory.list(None).is_err());
    }
}
