//! The place where Mergus publishes the data of a case (CFS-2): created by the program of the
//! data set, and changed only as Mergus changes it, by its pointer and its markers (SES-6.1,
//! SES-6.8).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use accipiter_contracts::calendar::{FractionDigits, utc_date_time_text};
use serde_json::json;

use crate::failure::Failure;

/// The environment of Mergus of every configuration.
const ENVIRONMENT: &str = "prod";

/// The program of a data set: it writes what Mergus published to the directory it is given.
const PROGRAM: &str = "create.py";

/// The catalog of Mergus of one case.
#[derive(Debug)]
pub struct MergusCatalog {
    catalog: PathBuf,
}

impl MergusCatalog {
    /// Creates the data set `data` of `fixtures` in `gold`, and without one, an empty catalog.
    ///
    /// # Errors
    ///
    /// [`Failure`] when the program of the data set fails.
    pub fn create(fixtures: &Path, data: Option<&str>, gold: &Path) -> Result<Self, Failure> {
        let catalog = gold.join("catalog");
        fs::create_dir_all(&catalog)
            .map_err(|error| Failure::new("create the catalog of Mergus", error))?;
        if let Some(data) = data {
            let what = format!("create the data `{data}`");
            let interpreter = if cfg!(windows) { "python" } else { "python3" };
            let output = Command::new(interpreter)
                .arg(fixtures.join("data").join(data).join(PROGRAM))
                .arg(gold)
                .output()
                .map_err(|error| Failure::new(&what, error))?;
            if !output.status.success() {
                let errors = String::from_utf8_lossy(&output.stderr);
                return Err(Failure::new(what, errors.trim_end()));
            }
        }
        Ok(Self { catalog })
    }

    /// Moves the pointer to the publication `manifest`, at the instant `now`.
    ///
    /// # Errors
    ///
    /// [`Failure`] when Mergus did not write that manifest, or the pointer cannot be written.
    pub fn publish(&self, manifest: &str, now: i128) -> Result<(), Failure> {
        let moved_at = utc_date_time_text(now, FractionDigits::Milliseconds);
        let pointer = json!({"manifest_id": manifest, "moved_at": moved_at});
        self.write(manifest, "latest", &pointer.to_string())
    }

    /// Marks the publication `manifest` as withdrawn.
    ///
    /// # Errors
    ///
    /// As [`MergusCatalog::publish`].
    pub fn withdraw(&self, manifest: &str) -> Result<(), Failure> {
        self.write(manifest, &format!("withdrawn/{manifest}.json"), "{}")
    }

    /// Writes `text` to the file `name` of the environment, in one step, for a manifest that
    /// exists.
    fn write(&self, manifest: &str, name: &str, text: &str) -> Result<(), Failure> {
        let what = format!("publish or withdraw `{manifest}`");
        let written = self.catalog.join(format!("manifests/{manifest}.json"));
        if !written.is_file() {
            return Err(Failure::new(what, "the data has no such manifest"));
        }
        let file = self.catalog.join("envs").join(ENVIRONMENT).join(name);
        let new = file.with_extension("new");
        let directory = file.parent().unwrap_or(&self.catalog);
        fs::create_dir_all(directory)
            .and_then(|()| fs::write(&new, text))
            .and_then(|()| fs::rename(&new, &file))
            .map_err(|error| Failure::new(what, error))
    }
}
