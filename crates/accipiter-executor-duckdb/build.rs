//! Checks, before compilation, that each signed extension of `extensions.pins`, `ducklake` and
//! `sqlite_scanner`, is present for the target platform with the SHA-256 the pins give it, and
//! hands its path and hash to the crate, which embeds it (EXD-2.4, decisions 0096 and 0103). It
//! downloads nothing: `just ducklake` fetches the files into `extensions/<platform>/` of the
//! repository beforehand.

use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use aws_lc_rs::digest::{SHA256, digest};

/// The pins, relative to this crate.
const PINS: &str = "extensions.pins";

/// The directory the fetch recipe writes to, relative to this crate.
const FETCHED: &str = "../../extensions";

/// The file names of the embedded extensions, each with the prefix of its environment
/// variables.
const EXTENSIONS: [(&str, &str); 2] = [
    ("ducklake", "ACCIPITER_DUCKLAKE"),
    ("sqlite_scanner", "ACCIPITER_SQLITE"),
];

fn main() {
    if let Err(error) = run() {
        println!("cargo::error={error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let crate_directory = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let pins_file = crate_directory.join(PINS);
    println!("cargo::rerun-if-changed={}", pins_file.display());
    let platform = target_platform()?;
    let pins = fs::read_to_string(&pins_file)?;
    let fetched = crate_directory.join(FETCHED).join(platform);
    for (name, variable) in EXTENSIONS {
        let pinned = pinned_sha256(&pins, name, platform)?;
        let file = checked_file(&fetched, name, platform, &pinned)?;
        println!("cargo::rustc-env={variable}_FILE={}", file.display());
        println!("cargo::rustc-env={variable}_SHA256={pinned}");
    }
    Ok(())
}

/// The path of the extension `name` in `directory`, once its SHA-256 is `pinned`.
fn checked_file(
    directory: &Path,
    name: &str,
    platform: &str,
    pinned: &str,
) -> Result<PathBuf, Box<dyn Error>> {
    let file = directory.join(format!("{name}.duckdb_extension"));
    println!("cargo::rerun-if-changed={}", file.display());
    let bytes = fs::read(&file).map_err(|error| {
        format!(
            "the {name} extension of {platform} is missing at {} ({error}); \
             run `just ducklake` before compiling (EXD-2.4)",
            file.display()
        )
    })?;
    let found = sha256_hex(&bytes);
    if found != pinned {
        return Err(format!(
            "the {name} extension at {} has SHA-256 {found}, not the pinned {pinned}; \
             run `just ducklake` again (EXD-2.4)",
            file.display()
        )
        .into());
    }
    Ok(file)
}

/// The platform name of the `DuckDB` project for the target of this build (TEC-1.5).
fn target_platform() -> Result<&'static str, Box<dyn Error>> {
    let os = std::env::var("CARGO_CFG_TARGET_OS")?;
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH")?;
    let env = std::env::var("CARGO_CFG_TARGET_ENV")?;
    match (os.as_str(), arch.as_str(), env.as_str()) {
        ("linux", "x86_64", "gnu") => Ok("linux_amd64"),
        ("macos", "x86_64", _) => Ok("osx_amd64"),
        ("macos", "aarch64", _) => Ok("osx_arm64"),
        ("windows", "x86_64", "msvc") => Ok("windows_amd64"),
        _ => Err(format!("{arch}-{os}-{env} is not a platform of TEC-1.5").into()),
    }
}

/// The SHA-256 that `pins` gives the extension `name` on `platform`: the third field of its
/// line.
fn pinned_sha256(pins: &str, name: &str, platform: &str) -> Result<String, Box<dyn Error>> {
    pins.lines()
        .filter(|line| !line.starts_with('#'))
        .map(str::split_whitespace)
        .find_map(|mut fields| {
            (fields.next() == Some(name) && fields.next() == Some(platform))
                .then(|| fields.next().map(str::to_owned))
        })
        .flatten()
        .ok_or_else(|| format!("{PINS} pins no {name} extension for {platform}").into())
}

/// The SHA-256 of `bytes`, in lower-case hexadecimal.
fn sha256_hex(bytes: &[u8]) -> String {
    digest(&SHA256, bytes)
        .as_ref()
        .iter()
        .fold(String::with_capacity(64), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        })
}
