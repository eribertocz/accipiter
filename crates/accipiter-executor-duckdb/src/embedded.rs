//! The signed `ducklake` extension of the `DuckDB` project, embedded in the binary for its
//! platform (EXD-2.4, decision 0096). The build script checked it against its pinned SHA-256;
//! while the connection is prepared, the worker writes it to its private extension directory
//! (EXD-3.5a) and checks that SHA-256 again before loading it.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use aws_lc_rs::digest::{SHA256, digest};

/// An extension file embedded in the binary, with its pinned SHA-256.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct EmbeddedExtension {
    name: &'static str,
    bytes: &'static [u8],
    sha256: &'static str,
}

/// The `ducklake` extension of the platform of this binary.
pub const DUCKLAKE: EmbeddedExtension = EmbeddedExtension {
    name: "ducklake",
    bytes: include_bytes!(env!("ACCIPITER_DUCKLAKE_FILE")),
    sha256: env!("ACCIPITER_DUCKLAKE_SHA256"),
};

impl std::fmt::Debug for EmbeddedExtension {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EmbeddedExtension")
            .field("name", &self.name)
            .field("sha256", &self.sha256)
            .finish_non_exhaustive()
    }
}

/// Why an embedded extension could not be written for loading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteFailure {
    /// The written file does not have the pinned SHA-256 (`ACC_EXD_ENGINE_VERSION`, EXD-2.4).
    Hash,
    /// The file could not be written or read back.
    Io,
}

impl EmbeddedExtension {
    /// The path of the extension file in `directory`.
    #[must_use]
    pub fn path_in(&self, directory: &Path) -> PathBuf {
        directory.join(format!("{}.duckdb_extension", self.name))
    }

    /// Writes the extension to `directory`, reads it back and checks its SHA-256 against the
    /// pinned one, and returns the path of the file to load (EXD-2.4).
    ///
    /// # Errors
    ///
    /// [`WriteFailure::Hash`] when the file has another hash, [`WriteFailure::Io`] when it
    /// cannot be written or read.
    pub fn write_checked(&self, directory: &Path) -> Result<PathBuf, WriteFailure> {
        let path = self.path_in(directory);
        fs::write(&path, self.bytes).map_err(|_| WriteFailure::Io)?;
        let written = fs::read(&path).map_err(|_| WriteFailure::Io)?;
        if sha256_hex(&written) == self.sha256 {
            Ok(path)
        } else {
            let _ = fs::remove_file(&path);
            Err(WriteFailure::Hash)
        }
    }

    /// The same extension with other contents, for the test of a changed embedded file.
    #[cfg(test)]
    pub(crate) const fn with_bytes(self, bytes: &'static [u8]) -> Self {
        Self { bytes, ..self }
    }
}

/// The SHA-256 of `bytes`, in lower-case hexadecimal.
fn sha256_hex(bytes: &[u8]) -> String {
    digest(&SHA256, bytes)
        .as_ref()
        .iter()
        .fold(String::with_capacity(64), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory(test: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("accipiter-embedded-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn exd_2_4_the_embedded_ducklake_is_written_with_its_pinned_hash() {
        let directory = directory("pinned");
        let path = DUCKLAKE.write_checked(&directory).unwrap();
        assert_eq!(fs::read(&path).unwrap(), DUCKLAKE.bytes);
        assert_eq!(sha256_hex(DUCKLAKE.bytes), DUCKLAKE.sha256);
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn exd_2_4_a_changed_embedded_file_is_refused() {
        let directory = directory("changed");
        let changed = DUCKLAKE.with_bytes(b"not the signed extension");
        assert_eq!(changed.write_checked(&directory), Err(WriteFailure::Hash));
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 0);
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn exd_2_4_the_hash_is_lower_case_hexadecimal() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
