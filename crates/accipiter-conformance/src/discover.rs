//! Where the case files are (CFS-2): `cases/<area>/<id>.toml`, `attacks/<id>.toml` and
//! `parity/<id>.toml` under `conformance/`. Other files, such as the CSV files next to a case
//! (CFS-3.4), are not cases.

use std::path::{Path, PathBuf};

use crate::specification::SetupError;

/// Where a case file is, which decides what its `area` must be (CFS-2.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    /// `cases/<area>/`.
    Area(String),
    /// `attacks/`.
    Attacks,
    /// `parity/`.
    Parity,
}

/// One case file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseFile {
    /// The path from the repository root, with `/` between its parts on every platform.
    pub name: String,
    /// The file name without `.toml`, which the `id` of the case must equal.
    pub stem: String,
    /// The directory the file is in.
    pub location: Location,
    /// The full path of the file.
    pub path: PathBuf,
}

/// Every case file under `<root>/conformance`, sorted by path.
///
/// # Errors
///
/// [`SetupError::Unreadable`] if a directory that exists cannot be read.
pub fn case_files(root: &Path) -> Result<Vec<CaseFile>, SetupError> {
    let conformance = root.join("conformance");
    let mut files = Vec::new();
    for area in directories(&conformance.join("cases"))? {
        let location = Location::Area(area.clone());
        files.extend(toml_files(&conformance, &["cases", &area], &location)?);
    }
    files.extend(toml_files(&conformance, &["attacks"], &Location::Attacks)?);
    files.extend(toml_files(&conformance, &["parity"], &Location::Parity)?);
    Ok(files)
}

/// The files of `files` that the case `id` can be in: its name without `.toml` is the `id`
/// (CFS-6.2).
#[must_use]
pub fn files_of(id: &str, files: Vec<CaseFile>) -> Vec<CaseFile> {
    files.into_iter().filter(|file| file.stem == id).collect()
}

/// The names of the directories in `directory`, sorted; none if it does not exist.
fn directories(directory: &Path) -> Result<Vec<String>, SetupError> {
    Ok(entries(directory)?
        .into_iter()
        .filter(|(_, path)| path.is_dir())
        .map(|(name, _)| name)
        .collect())
}

fn toml_files(
    conformance: &Path,
    parts: &[&str],
    location: &Location,
) -> Result<Vec<CaseFile>, SetupError> {
    let directory = parts
        .iter()
        .fold(conformance.to_path_buf(), |path, part| path.join(part));
    Ok(entries(&directory)?
        .into_iter()
        .filter(|(_, path)| path.is_file())
        .filter_map(|(name, path)| {
            let stem = name.strip_suffix(".toml")?.to_owned();
            Some(CaseFile {
                name: format!("conformance/{}/{name}", parts.join("/")),
                stem,
                location: location.clone(),
                path,
            })
        })
        .collect())
}

/// The entries of `directory` with a UTF-8 name, sorted by name; none if it does not exist.
fn entries(directory: &Path) -> Result<Vec<(String, PathBuf)>, SetupError> {
    if !directory.exists() {
        return Ok(Vec::new());
    }
    let unreadable = || SetupError::Unreadable(directory.to_path_buf());
    let mut found = Vec::new();
    for entry in std::fs::read_dir(directory).map_err(|_| unreadable())? {
        let entry = entry.map_err(|_| unreadable())?;
        if let Ok(name) = entry.file_name().into_string() {
            found.push((name, entry.path()));
        }
    }
    found.sort();
    Ok(found)
}
