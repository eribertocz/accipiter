//! ERR-1.6, OPS-5.2: the targets of the restricted technical log and of the metric observations
//! are written once, in `accipiter_contracts::telemetry`, so that an emitter and the subscriber
//! that keeps restricted entries out of the export cannot name different targets.

#![cfg(test)]

use std::fs;
use std::path::{Path, PathBuf};

use accipiter_contracts::telemetry::{METRIC_TARGET, RESTRICTED_TARGET};

/// The one file allowed to write the targets literally.
const DEFINITION: &str = "accipiter-contracts/src/telemetry.rs";

/// Every Rust file under `directory`, build outputs excluded, in a stable order.
fn rust_files(directory: &Path, found: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            if path.file_name().is_some_and(|name| name != "target") {
                rust_files(&path, found);
            }
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn err_1_6_no_crate_writes_a_telemetry_target_literally() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut files = Vec::new();
    rust_files(crates, &mut files);
    assert!(files.iter().any(|file| file.ends_with(DEFINITION)));
    let mut literal_copies = Vec::new();
    for file in &files {
        let relative = file.strip_prefix(crates).unwrap();
        if relative == Path::new(DEFINITION) {
            continue;
        }
        let text = fs::read_to_string(file).unwrap();
        for target in [RESTRICTED_TARGET, METRIC_TARGET] {
            if text.contains(&format!("\"{target}\"")) {
                literal_copies.push(format!("{} writes \"{target}\"", relative.display()));
            }
        }
    }
    assert!(literal_copies.is_empty(), "{literal_copies:#?}");
}
