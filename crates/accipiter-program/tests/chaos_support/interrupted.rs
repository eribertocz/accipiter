//! The parts of a replica that a test interrupts, and puts back when it ends.

use std::fs;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};

/// A directory that is away, with a file in its place, so that nothing in it can be read or
/// written and nothing creates it again.
pub struct Interrupted {
    path: PathBuf,
    away: PathBuf,
}

impl Interrupted {
    /// Moves the directory `path` to `away`.
    pub fn new(path: PathBuf, away: PathBuf) -> Self {
        fs::rename(&path, &away).unwrap();
        fs::write(&path, b"").unwrap();
        Self { path, away }
    }

    /// Puts the directory back.
    pub fn restore(self) {
        drop(self);
    }
}

impl Drop for Interrupted {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        let _ = fs::rename(&self.away, &self.path);
    }
}

/// The data files of a store that does not answer. Each one still exists, since a file that does
/// not is a version that expired (EXD-4.7), but cannot be opened: it is a socket.
pub struct Unreachable {
    /// Where each data file is meanwhile, and its name.
    files: Vec<(PathBuf, PathBuf)>,
    down: PathBuf,
    _socket: UnixListener,
}

impl Unreachable {
    /// Makes every file under `store` a second name of a socket at `down`, a path short enough for
    /// one.
    pub fn new(store: &Path, down: &Path) -> Self {
        let socket = UnixListener::bind(down).unwrap();
        let mut files = Vec::new();
        let mut directories = vec![store.to_owned()];
        while let Some(directory) = directories.pop() {
            for entry in fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    directories.push(path);
                } else {
                    files.push((path.with_extension("away"), path));
                }
            }
        }
        assert!(!files.is_empty(), "the store has data files");
        for (away, file) in &files {
            fs::rename(file, away).unwrap();
            fs::hard_link(down, file).unwrap();
        }
        Self {
            files,
            down: down.to_owned(),
            _socket: socket,
        }
    }

    /// Makes every file readable again.
    pub fn restore(self) {
        drop(self);
    }
}

impl Drop for Unreachable {
    fn drop(&mut self) {
        for (away, file) in &self.files {
            // It replaces the socket in one step.
            let _ = fs::rename(away, file);
        }
        let _ = fs::remove_file(&self.down);
    }
}
