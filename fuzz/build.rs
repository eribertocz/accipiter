//! Gives the targets the test implementations that the tests of the crates already have
//! (TST-2.13), so that none is written twice: the helpers of `crates/<crate>/tests/common/`,
//! copied without the one line that keeps them out of any program that is not a test.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The module of the library that holds the helpers, and the crate they come from. Each crate keeps
/// its place beside the others, since the helpers of a door take some of those of another.
const HELPERS: [(&str, &str); 4] = [
    ("door", "accipiter-door-api"),
    ("mcp", "accipiter-door-mcp"),
    ("identity", "accipiter-identity"),
    ("session", "accipiter-session"),
];

/// The line of a helper that keeps it out of a program that is not a test.
const TESTS_ONLY: &str = "#![cfg(test)]\n";

fn main() -> io::Result<()> {
    let output = PathBuf::from(std::env::var_os("OUT_DIR").ok_or(io::ErrorKind::NotFound)?);
    let mut modules = String::new();
    for (module, name) in HELPERS {
        let tests = Path::new("../crates").join(name).join("tests");
        for folder in ["common", "fixtures"] {
            let source = tests.join(folder);
            println!("cargo::rerun-if-changed={}", source.display());
            if source.is_dir() {
                copy(&source, &output.join(name).join("tests").join(folder))?;
            }
        }
        modules.push_str(&format!(
            "/// The test helpers of `{name}`.\n#[path = \"{name}/tests/common/mod.rs\"]\npub mod {module};\n"
        ));
    }
    fs::write(output.join("helpers.rs"), modules)
}

/// Copies the folder `source` to `target`, each Rust file without [`TESTS_ONLY`].
fn copy(source: &Path, target: &Path) -> io::Result<()> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let path = entry?.path();
        let copied = target.join(path.file_name().ok_or(io::ErrorKind::InvalidInput)?);
        if path.is_dir() {
            copy(&path, &copied)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            fs::write(copied, fs::read_to_string(&path)?.replace(TESTS_ONLY, ""))?;
        } else {
            fs::copy(&path, copied)?;
        }
    }
    Ok(())
}
