//! What a worker process sets on its engine before its first query, and in which order
//! (EXD-3.1 to EXD-3.4).

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::path::{MAIN_SEPARATOR, PathBuf};

use serde::{Deserialize, Serialize};

use crate::embedded::{DUCKLAKE, EmbeddedExtension, SQLITE};

/// The closed list of extensions of EXD-2.4 from 0.4.0, by the names the engine reports:
/// `sqlite_scanner` is the `sqlite` extension (decision 0103). They are loaded while the
/// connection is prepared and never downloaded (EXD-2.3).
pub const EXTENSIONS: [&str; 4] = ["icu", "parquet", "ducklake", "sqlite_scanner"];

/// The extensions of [`EXTENSIONS`] compiled into the engine.
const COMPILED_EXTENSIONS: [&str; 2] = ["icu", "parquet"];

/// The resources of one worker process, from the configuration of its lane (EXD-3.1, LIM-1.1):
/// `worker_memory`, `worker_threads` and `worker_temp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaneResources {
    memory_bytes: u64,
    threads: NonZeroU32,
    temporary_bytes: u64,
}

impl LaneResources {
    /// A memory cap of `memory_bytes`, `threads` threads and at most `temporary_bytes` in the
    /// temporary directory.
    #[must_use]
    pub const fn new(memory_bytes: u64, threads: NonZeroU32, temporary_bytes: u64) -> Self {
        Self {
            memory_bytes,
            threads,
            temporary_bytes,
        }
    }

    /// The memory cap, in bytes.
    #[must_use]
    pub const fn memory_bytes(&self) -> u64 {
        self.memory_bytes
    }

    /// The number of threads.
    #[must_use]
    pub const fn threads(&self) -> NonZeroU32 {
        self.threads
    }

    /// The maximum size of the temporary directory, in bytes.
    #[must_use]
    pub const fn temporary_bytes(&self) -> u64 {
        self.temporary_bytes
    }
}

/// Everything a worker process needs to prepare its engine: the resources of its lane, its own
/// temporary directory, the directory that holds the extension directories, and the locations
/// of the sources it may read (EXD-3.1, EXD-3.2, EXD-3.5a).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preparation {
    resources: LaneResources,
    temporary_directory: PathBuf,
    extension_root: PathBuf,
    source_locations: Vec<String>,
}

impl Preparation {
    /// The preparation of a process with `resources`, the temporary directory
    /// `temporary_directory`, its extension directory under `extension_root`
    /// (`<storage.local_temp>/extensions`, EXD-3.5a), and read access to `source_locations`:
    /// the locations of the sources of the manifest, local directories or remote prefixes
    /// (EXD-3.2).
    #[must_use]
    pub const fn new(
        resources: LaneResources,
        temporary_directory: PathBuf,
        extension_root: PathBuf,
        source_locations: Vec<String>,
    ) -> Self {
        Self {
            resources,
            temporary_directory,
            extension_root,
            source_locations,
        }
    }

    /// The resources of the lane.
    #[must_use]
    pub const fn resources(&self) -> &LaneResources {
        &self.resources
    }

    /// The temporary directory of the process.
    #[must_use]
    pub const fn temporary_directory(&self) -> &PathBuf {
        &self.temporary_directory
    }

    /// The directory that holds the extension directories, `<storage.local_temp>/extensions`
    /// (EXD-3.5a).
    #[must_use]
    pub const fn extension_root(&self) -> &PathBuf {
        &self.extension_root
    }

    /// Whether a process of this preparation may read exactly the locations `locations`, those
    /// of one publication, and no other (EXD-3.2, EXD-4.8).
    #[must_use]
    pub fn is_prepared_for(&self, locations: &BTreeSet<String>) -> bool {
        self.source_locations.len() == locations.len()
            && self
                .source_locations
                .iter()
                .all(|location| locations.contains(location))
    }

    /// The same preparation, for a process that reads `locations` instead, those of the
    /// publication it is prepared for (EXD-3.2, EXD-4.8).
    #[must_use]
    pub fn reading(&self, locations: &BTreeSet<String>) -> Self {
        Self {
            source_locations: locations.iter().cloned().collect(),
            ..self.clone()
        }
    }

    /// The directories the engine may read and write: the source locations, then the
    /// temporary directory, each ending with a separator so that it is a directory prefix
    /// (EXD-3.2, step 2).
    #[must_use]
    pub fn allowed_directories(&self) -> Vec<String> {
        let temporary = self.temporary_directory.to_string_lossy().into_owned();
        self.source_locations
            .iter()
            .cloned()
            .chain([temporary])
            .map(|location| {
                if location.ends_with('/') || location.ends_with(MAIN_SEPARATOR) {
                    location
                } else {
                    format!("{location}{MAIN_SEPARATOR}")
                }
            })
            .collect()
    }

    /// The settings given to the engine when it is opened, before any statement: no automatic
    /// installation or loading of extensions (EXD-2.3), no secrets stored on disk, so that the
    /// engine never reads or writes a secret directory (EXD-4.3), and the memory cap, the threads, the
    /// temporary directory and its maximum size of the lane (EXD-3.1). None of them changes a
    /// result (EXD-3.4).
    #[must_use]
    pub fn opening_settings(&self) -> Vec<(&'static str, String)> {
        let resources = &self.resources;
        vec![
            ("autoinstall_known_extensions", "false".to_owned()),
            ("autoload_known_extensions", "false".to_owned()),
            ("allow_community_extensions", "false".to_owned()),
            ("allow_unsigned_extensions", "false".to_owned()),
            ("allow_persistent_secrets", "false".to_owned()),
            ("memory_limit", format!("{}B", resources.memory_bytes)),
            ("threads", resources.threads.to_string()),
            (
                "temp_directory",
                self.temporary_directory.to_string_lossy().into_owned(),
            ),
            (
                "max_temp_directory_size",
                format!("{}B", resources.temporary_bytes),
            ),
        ]
    }

    /// The steps of EXD-3.2 once the engine is open, in their order: load the extensions,
    /// set `allowed_directories`, set `enable_external_access = false`, and lock the
    /// configuration (EXD-3.3). The catalogs of a publication are attached by the query that
    /// reads them, inside the allowed directories (EXD-4.8): attaching changes no setting.
    #[must_use]
    pub fn steps(&self) -> Vec<Step> {
        let mut steps: Vec<Step> = COMPILED_EXTENSIONS
            .iter()
            .map(|name| Step::Load(name))
            .collect();
        steps.push(Step::LoadEmbedded(DUCKLAKE));
        steps.push(Step::LoadEmbedded(SQLITE));
        steps.push(Step::AllowDirectories(self.allowed_directories()));
        steps.push(Step::DisableExternalAccess);
        steps.push(Step::LockConfiguration);
        steps
    }
}

/// One step of the preparation of EXD-3.2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Load one extension compiled into the engine (EXD-2.4).
    Load(&'static str),
    /// Write one extension embedded in the binary to the extension directory of the process
    /// (EXD-3.5a), check its SHA-256 and load it from that file, with the signature check on
    /// (EXD-2.4).
    LoadEmbedded(EmbeddedExtension),
    /// Set `allowed_directories` to these directories.
    AllowDirectories(Vec<String>),
    /// Set `enable_external_access = false`.
    DisableExternalAccess,
    /// Set `lock_configuration = true` (EXD-3.3).
    LockConfiguration,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preparation() -> Preparation {
        Preparation::new(
            LaneResources::new(4 << 30, NonZeroU32::new(4).unwrap(), 8 << 30),
            PathBuf::from("temporary"),
            PathBuf::from("extensions"),
            vec!["/data/gold".to_owned(), "s3://bucket/prefix/".to_owned()],
        )
    }

    #[test]
    fn exd_4_8_a_process_is_prepared_for_exactly_the_locations_of_one_publication() {
        let locations = |items: &[&str]| -> BTreeSet<String> {
            items.iter().map(|item| (*item).to_owned()).collect()
        };
        let prepared = preparation();
        assert!(prepared.is_prepared_for(&locations(&["s3://bucket/prefix/", "/data/gold"])));
        assert!(!prepared.is_prepared_for(&locations(&["/data/gold"])));
        assert!(!prepared.is_prepared_for(&locations(&[])));
        let other = prepared.reading(&locations(&["/data/silver"]));
        assert!(other.is_prepared_for(&locations(&["/data/silver"])));
        assert_eq!(other.temporary_directory(), prepared.temporary_directory());
    }

    #[test]
    fn exd_3_2_the_steps_follow_their_order() {
        let sep = MAIN_SEPARATOR;
        assert_eq!(
            preparation().steps(),
            vec![
                Step::Load("icu"),
                Step::Load("parquet"),
                Step::LoadEmbedded(DUCKLAKE),
                Step::LoadEmbedded(SQLITE),
                Step::AllowDirectories(vec![
                    format!("/data/gold{sep}"),
                    "s3://bucket/prefix/".to_owned(),
                    format!("temporary{sep}"),
                ]),
                Step::DisableExternalAccess,
                Step::LockConfiguration,
            ]
        );
    }

    #[test]
    fn exd_3_1_the_lane_sets_memory_threads_and_temporary_directory() {
        let settings = preparation().opening_settings();
        let value = |name: &str| {
            settings
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.clone())
        };
        assert_eq!(value("memory_limit"), Some("4294967296B".to_owned()));
        assert_eq!(value("threads"), Some("4".to_owned()));
        assert_eq!(value("temp_directory"), Some("temporary".to_owned()));
        assert_eq!(
            value("max_temp_directory_size"),
            Some("8589934592B".to_owned())
        );
    }

    #[test]
    fn exd_2_3_no_extension_is_installed_or_loaded_automatically() {
        let settings = preparation().opening_settings();
        for name in [
            "autoinstall_known_extensions",
            "autoload_known_extensions",
            "allow_community_extensions",
            "allow_unsigned_extensions",
        ] {
            assert!(settings.contains(&(name, "false".to_owned())), "{name}");
        }
    }

    #[test]
    fn exd_4_3_no_secret_is_stored_on_disk() {
        let settings = preparation().opening_settings();
        assert!(settings.contains(&("allow_persistent_secrets", "false".to_owned())));
    }

    #[test]
    fn exd_2_4_the_extensions_of_0_4_0() {
        assert_eq!(EXTENSIONS, ["icu", "parquet", "ducklake", "sqlite_scanner"]);
    }
}
