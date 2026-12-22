//! Where the worker binary is (OPS-1.1).

use std::path::{Path, PathBuf};

use super::ServeFailure;

/// The name of the worker binary, next to the main one (OPS-1.1).
const WORKER: &str = "accipiter-worker";

/// The `accipiter-worker` binary in the directory of the running `accipiter` (OPS-1.1).
///
/// # Errors
///
/// [`ServeFailure::WorkerMissing`] when it is not there.
pub fn worker_program(main: &Path) -> Result<PathBuf, ServeFailure> {
    let name = format!("{WORKER}{}", std::env::consts::EXE_SUFFIX);
    let worker = main.parent().ok_or(ServeFailure::WorkerMissing)?.join(name);
    if worker.is_file() {
        Ok(worker)
    } else {
        Err(ServeFailure::WorkerMissing)
    }
}
