//! Emptying the temporary directory of a process, when it starts and when it ends (EXD-3.5).

use std::fs;
use std::io;
use std::path::Path;

/// Removes every entry of the directory at `path`, which stays, empty.
///
/// # Errors
///
/// The error of the system when an entry cannot be removed.
pub fn empty_directory(path: &Path) -> io::Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exd_3_5_emptying_removes_files_and_directories_and_keeps_the_directory() {
        let path = std::env::temp_dir().join(format!(
            "accipiter-temporary-{}-emptying",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(path.join("spill").join("deeper")).unwrap();
        fs::write(path.join("spill").join("deeper").join("block"), b"x").unwrap();
        fs::write(path.join("file"), b"y").unwrap();
        empty_directory(&path).unwrap();
        assert!(path.is_dir());
        assert_eq!(fs::read_dir(&path).unwrap().count(), 0);
        fs::remove_dir(&path).unwrap();
    }
}
