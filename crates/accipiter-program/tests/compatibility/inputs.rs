//! What the coexistence test needs before it starts: the binaries of the previous release, which
//! `scripts/ci/fetch_previous_release.py` downloads and checks against the release's
//! `SHA256SUMS` (TST-2.14, CIN-4.3), the worker binary built from the branch, and the upstream
//! test data of TST-3.5. Without one of them the test prints one line that starts with `skip`,
//! or fails when `CI` is set.

use std::path::{Path, PathBuf};

/// The variable that names the directory of the binaries of the previous release.
const PREVIOUS_RELEASE: &str = "ACCIPITER_TEST_PREVIOUS_RELEASE";

/// The Mergus commit of TST-3.5.
const MERGUS_COMMIT: &str = "c0279481571c0c95d87bc5159cd49ab878b48c78";

/// The Menura commit of TEC-3.
const MENURA_COMMIT: &str = "7763df36b6a3a9cfbf6d225dedc7dae0ac7e211b";

/// The Menura conformance model whose catalog documents, model and data the test uses.
const MODEL: &str = "cat-state-valid-001";

/// The inputs of the test.
pub struct Inputs {
    /// The directory with `accipiter` and `accipiter-worker` of the previous release.
    pub previous: PathBuf,
    /// `accipiter-worker` built from the branch.
    pub worker: PathBuf,
    /// The directory of the Menura conformance model.
    pub model: PathBuf,
    /// The example manifest Mergus publishes.
    pub manifest: PathBuf,
}

impl Inputs {
    /// Every input, or `None` after the skip line when one is absent outside CI.
    pub fn find() -> Option<Self> {
        let previous = previous_release()?;
        let worker = present(
            sibling_of_test(&format!("accipiter-worker{}", std::env::consts::EXE_SUFFIX)),
            "the accipiter-worker binary of the branch (build the workspace)",
        )?;
        let upstream = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/upstream");
        let model = present(
            upstream
                .join("menura")
                .join(MENURA_COMMIT)
                .join("conformance/models")
                .join(MODEL),
            "the Menura conformance model (run `just upstream`)",
        )?;
        let manifest = present(
            upstream
                .join("mergus")
                .join(MERGUS_COMMIT)
                .join("schemas/mergus_manifest/v1/valid/first_manifest.json"),
            "the Mergus example manifest (run `just upstream`)",
        )?;
        Some(Self {
            previous,
            worker,
            model,
            manifest,
        })
    }

    /// The `accipiter` binary of the previous release.
    pub fn previous_program(&self) -> PathBuf {
        self.previous
            .join(format!("accipiter{}", std::env::consts::EXE_SUFFIX))
    }
}

/// The directory of the binaries of the previous release, with both of them in it.
fn previous_release() -> Option<PathBuf> {
    let Some(directory) = std::env::var_os(PREVIOUS_RELEASE) else {
        return absent(&format!(
            "{PREVIOUS_RELEASE} is not set: scripts/ci/fetch_previous_release.py fetches v0.3.1"
        ));
    };
    let directory = PathBuf::from(directory);
    let suffix = std::env::consts::EXE_SUFFIX;
    for binary in ["accipiter", "accipiter-worker"] {
        present(
            directory.join(format!("{binary}{suffix}")),
            &format!("{binary} of the previous release"),
        )?;
    }
    Some(directory)
}

/// The file `name` in the profile directory that holds this test binary.
fn sibling_of_test(name: &str) -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|test| {
            test.ancestors()
                .map(|directory| directory.join(name))
                .find(|candidate| candidate.is_file())
        })
        .unwrap_or_else(|| PathBuf::from(name))
}

/// `path` when it exists; otherwise the skip line of `what`, or a failure when `CI` is set.
fn present(path: PathBuf, what: &str) -> Option<PathBuf> {
    if path.exists() {
        return Some(path);
    }
    absent(&format!("{what} is absent"))
}

/// The skip line of `reason`, or a failure when `CI` is set.
fn absent<T>(reason: &str) -> Option<T> {
    assert!(std::env::var_os("CI").is_none(), "{reason}");
    println!("skip compatibility ({reason})");
    None
}
