//! One spool: a file that only grows, whose parts are written at its end and read from its
//! start, each preceded by the length of what it takes encrypted.

use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::Arc;

use accipiter_ports::{Randomness, Spool, StoreError};

use super::Room;
use super::directory::SpoolDirectory;
use super::sealing::SpoolKey;

/// The bytes of the length that precedes a part.
const LENGTH: usize = size_of::<u64>();

/// A part that waits in the file, or was read from it: where it starts and its place.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Position {
    offset: u64,
    place: u64,
}

impl Position {
    /// The position after a part of `bytes` bytes.
    const fn after(self, bytes: u64) -> Self {
        Self {
            offset: self.offset.saturating_add(bytes),
            place: self.place.saturating_add(1),
        }
    }
}

/// The file of one spool, deleted when it is dropped.
pub(super) struct SpoolFile {
    file: File,
    path: PathBuf,
    key: SpoolKey,
    written: Position,
    read: Position,
    /// The bytes taken from `room`, given back when the file is deleted.
    taken: u64,
    room: Arc<Room>,
    /// The directory of the file, which outlives it.
    _directory: Arc<SpoolDirectory>,
}

impl SpoolFile {
    /// Creates an empty spool in `directory`, under a key and a name drawn from `randomness`.
    pub(super) fn create(
        directory: &Arc<SpoolDirectory>,
        room: &Arc<Room>,
        randomness: &dyn Randomness,
    ) -> Result<Self, StoreError> {
        let key = SpoolKey::draw(randomness).ok_or(StoreError::Unavailable)?;
        let mut name = [0_u8; 16];
        randomness
            .fill(&mut name)
            .map_err(|_| StoreError::Unavailable)?;
        let path = directory.path_of(&format!("{:032x}", u128::from_be_bytes(name)));
        let file = create_private(&path).map_err(|error| failure(&error))?;
        Ok(Self {
            file,
            path,
            key,
            written: Position::default(),
            read: Position::default(),
            taken: 0,
            room: Arc::clone(room),
            _directory: Arc::clone(directory),
        })
    }

    /// The part at the read position, still encrypted, whose length must fit in what was written.
    fn read_sealed(&mut self) -> io::Result<Vec<u8>> {
        self.file.seek(SeekFrom::Start(self.read.offset))?;
        let mut length = [0_u8; LENGTH];
        self.file.read_exact(&mut length)?;
        let length = u64::from_le_bytes(length);
        let end = self
            .read
            .offset
            .checked_add(framed(length).ok_or(ErrorKind::InvalidData)?);
        if end.is_none_or(|end| end > self.written.offset) {
            return Err(ErrorKind::InvalidData.into());
        }
        let length = usize::try_from(length).map_err(|_| ErrorKind::InvalidData)?;
        let mut sealed = vec![0; length];
        self.file.read_exact(&mut sealed)?;
        Ok(sealed)
    }
}

impl Spool for SpoolFile {
    fn write(&mut self, mut part: Vec<u8>) -> Result<(), StoreError> {
        self.key
            .seal(self.written.place, &mut part)
            .ok_or(StoreError::Unavailable)?;
        let length = u64::try_from(part.len()).map_err(|_| StoreError::Full)?;
        let bytes = framed(length).ok_or(StoreError::Full)?;
        self.room.take(bytes)?;
        self.taken = self.taken.saturating_add(bytes);
        self.file
            .seek(SeekFrom::Start(self.written.offset))
            .and_then(|_| self.file.write_all(&length.to_le_bytes()))
            .and_then(|()| self.file.write_all(&part))
            .map_err(|error| failure(&error))?;
        self.written = self.written.after(bytes);
        Ok(())
    }

    fn read(&mut self) -> Result<Option<Vec<u8>>, StoreError> {
        if self.read == self.written {
            return Ok(None);
        }
        let mut part = self.read_sealed().map_err(|_| StoreError::Unavailable)?;
        let bytes = u64::try_from(part.len())
            .ok()
            .and_then(framed)
            .ok_or(StoreError::Unavailable)?;
        self.key
            .open(self.read.place, &mut part)
            .ok_or(StoreError::Unavailable)?;
        self.read = self.read.after(bytes);
        Ok(Some(part))
    }
}

impl Drop for SpoolFile {
    fn drop(&mut self) {
        // A file that cannot be deleted now is deleted with its directory, and nobody can read it.
        let _ = std::fs::remove_file(&self.path);
        self.room.give_back(self.taken);
    }
}

/// The bytes a part of `length` encrypted bytes takes in the file.
fn framed(length: u64) -> Option<u64> {
    length.checked_add(u64::try_from(LENGTH).ok()?)
}

/// What the error of the system `error` means for the request (LIM-7.2a).
fn failure(error: &io::Error) -> StoreError {
    match error.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::FileTooLarge => {
            StoreError::Full
        }
        _ => StoreError::Unavailable,
    }
}

/// Creates the file at `path`, which must not exist, with no permission for others.
fn create_private(path: &std::path::Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lim_7_2a_only_a_disk_without_room_is_full() {
        let full = [
            ErrorKind::StorageFull,
            ErrorKind::QuotaExceeded,
            ErrorKind::FileTooLarge,
        ];
        for kind in full {
            assert_eq!(failure(&kind.into()), StoreError::Full);
        }
        for kind in [ErrorKind::PermissionDenied, ErrorKind::NotFound] {
            assert_eq!(failure(&kind.into()), StoreError::Unavailable);
        }
    }
}
