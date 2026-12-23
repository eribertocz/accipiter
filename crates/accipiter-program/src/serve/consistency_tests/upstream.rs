//! The inputs of the consistency cases: the S3-compatible server of `just object-storage`, the
//! upstream test data at its pinned commits (TST-3.5), fetched by `just upstream`, and the
//! worker binary. Without one of them a case prints one skip line, or fails when `CI` is set.

use std::fs;
use std::path::{Path, PathBuf};

/// The Menura commit of TEC-3.
const MENURA_COMMIT: &str = "04a916933bbbce2856a49359893b8e0d786353f8";
/// The Mergus commit of TST-3.5.
const MERGUS_COMMIT: &str = "9989f3944adb52786f3e6400269cd0a18324c770";
/// The variable that names the server; its absence means the server is not there.
const ENDPOINT: &str = "ACCIPITER_TEST_S3_ENDPOINT";

/// The `DuckLake` catalog of a run: its metadata file, its data and the directory of the
/// embedded extension the fixture loads.
pub(super) struct Lake {
    pub(super) metadata: PathBuf,
    pub(super) data: PathBuf,
    pub(super) extensions: PathBuf,
}

/// The upstream inputs of a run and its lake.
pub(super) struct Inputs {
    /// The Menura conformance model `cat-state-valid-001`.
    pub(super) model: PathBuf,
    /// The Menura conformance model `cat-state-other-schema-001`.
    pub(super) other: PathBuf,
    /// The Mergus example `valid/first_manifest.json`.
    pub(super) example: Vec<u8>,
    /// The Mergus example `invalid/missing_hash.json`.
    pub(super) invalid: Vec<u8>,
    /// The lake of the run.
    pub(super) lake: Lake,
}

/// Present only outside CI; in CI a missing input fails.
fn present(path: PathBuf, what: &str) -> Option<PathBuf> {
    if path.exists() {
        return Some(path);
    }
    assert!(std::env::var_os("CI").is_none(), "{what} is absent");
    println!("skip: {what} is absent");
    None
}

/// The value of the variable `name`, which the `object-storage` job sets.
pub(super) fn variable(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

/// The inputs of a run whose lake lives under `root`, and the worker binary; `None` when one
/// is absent outside CI.
/// Without `server`, the run needs no S3-compatible server.
pub(super) fn inputs(root: &Path, server: bool) -> Option<(Inputs, PathBuf)> {
    if server && std::env::var_os(ENDPOINT).is_none() {
        assert!(
            std::env::var_os("CI").is_none(),
            "the S3-compatible server is not configured: {ENDPOINT} is not set"
        );
        println!("skip: the S3-compatible server of `just object-storage` is not configured");
        return None;
    }
    let upstream = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/upstream");
    let models = upstream
        .join("menura")
        .join(MENURA_COMMIT)
        .join("conformance/models");
    let examples = upstream
        .join("mergus")
        .join(MERGUS_COMMIT)
        .join("schemas/mergus_manifest/v1");
    let absent = "the upstream test data (run `just upstream`)";
    let model = present(models.join("cat-state-valid-001"), absent)?;
    let other = present(models.join("cat-state-other-schema-001"), absent)?;
    let example = present(examples.join("valid/first_manifest.json"), absent)?;
    let invalid = present(examples.join("invalid/missing_hash.json"), absent)?;
    let worker = worker_program()?;
    let lake = private_directory(root, "lake");
    let inputs = Inputs {
        model,
        other,
        example: fs::read(example).unwrap(),
        invalid: fs::read(invalid).unwrap(),
        lake: Lake {
            metadata: lake.join("conformance.ducklake"),
            data: private_directory(&lake, "files"),
            extensions: private_directory(root, "fixture-extensions"),
        },
    };
    Some((inputs, worker))
}

/// The worker binary, built with the workspace in the profile directory of this test.
fn worker_program() -> Option<PathBuf> {
    let name = format!("accipiter-worker{}", std::env::consts::EXE_SUFFIX);
    let test = std::env::current_exe().ok()?;
    let binary = test
        .ancestors()
        .map(|directory| directory.join(&name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| PathBuf::from(&name));
    present(binary, "the accipiter-worker binary (build the workspace)")
}

#[cfg(unix)]
fn restrict(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(not(unix))]
fn restrict(_path: &Path, _mode: u32) {}

/// The directory `name` under `root`, readable by its owner only.
pub(super) fn private_directory(root: &Path, name: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(&path).unwrap();
    restrict(&path, 0o700);
    path
}

/// Writes the secrets directory `secrets` of `directory`, owner only (OPS-4.1), with `files`.
pub(super) fn write_secrets(directory: &Path, files: &[(&str, &str)]) -> PathBuf {
    let secrets = private_directory(directory, "secrets");
    for (name, content) in files {
        let file = secrets.join(name);
        fs::write(&file, content).unwrap();
        restrict(&file, 0o600);
    }
    secrets
}
