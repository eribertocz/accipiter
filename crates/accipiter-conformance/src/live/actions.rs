//! The actions of the test environment on the objects of a place (CFS-3.2).

use std::fs;
use std::path::{Path, PathBuf};

use crate::failure::Failure;

/// Replaces `from` by `to` in every object below `place` whose path in it starts with `under`.
///
/// # Errors
///
/// [`Failure`] when no object holds `from`, or one cannot be written.
pub fn alter(place: &Path, under: &str, from: &str, to: &str) -> Result<(), Failure> {
    let failed = |error| Failure::new("alter an object", error);
    let mut altered = 0_usize;
    for file in files(place).map_err(failed)? {
        let name = file.strip_prefix(place).unwrap_or(&file);
        if !name.to_string_lossy().replace('\\', "/").starts_with(under) {
            continue;
        }
        // An object that is not text holds no text to replace.
        let Ok(text) = String::from_utf8(fs::read(&file).map_err(failed)?) else {
            continue;
        };
        if text.contains(from) {
            fs::write(&file, text.replace(from, to)).map_err(failed)?;
            altered += 1;
        }
    }
    if altered == 0 {
        return Err(Failure::new("alter an object", "none holds the text"));
    }
    Ok(())
}

/// Every file below `directory`.
fn files(directory: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            found.extend(files(&path)?);
        } else {
            found.push(path);
        }
    }
    Ok(found)
}
