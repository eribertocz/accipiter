//! Checks, before compilation, that the signed `ducklake` extension of the target platform is
//! present with the SHA-256 that `ducklake.pins` gives it, and hands its path and hash to the
//! crate, which embeds it (EXD-2.4, decision 0096). It downloads nothing: `just ducklake`
//! fetches the file into `extensions/<platform>/` of the repository beforehand.

use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

use aws_lc_rs::digest::{SHA256, digest};

/// The pins, relative to this crate.
const PINS: &str = "ducklake.pins";

/// The directory the fetch recipe writes to, relative to this crate.
const FETCHED: &str = "../../extensions";

/// The name of the extension file.
const FILE_NAME: &str = "ducklake.duckdb_extension";

fn main() {
    if let Err(error) = run() {
        println!("cargo::error={error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let crate_directory = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let pins = crate_directory.join(PINS);
    println!("cargo::rerun-if-changed={}", pins.display());
    let platform = target_platform()?;
    let pinned = pinned_sha256(&fs::read_to_string(&pins)?, platform)?;
    let file = crate_directory.join(FETCHED).join(platform).join(FILE_NAME);
    println!("cargo::rerun-if-changed={}", file.display());
    let bytes = fs::read(&file).map_err(|error| {
        format!(
            "the ducklake extension of {platform} is missing at {} ({error}); \
             run `just ducklake` before compiling (EXD-2.4)",
            file.display()
        )
    })?;
    let found = sha256_hex(&bytes);
    if found != pinned {
        return Err(format!(
            "the ducklake extension at {} has SHA-256 {found}, not the pinned {pinned}; \
             run `just ducklake` again (EXD-2.4)",
            file.display()
        )
        .into());
    }
    println!(
        "cargo::rustc-env=ACCIPITER_DUCKLAKE_FILE={}",
        file.display()
    );
    println!("cargo::rustc-env=ACCIPITER_DUCKLAKE_SHA256={pinned}");
    Ok(())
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

/// The SHA-256 that `pins` gives `platform`: the second field of its line.
fn pinned_sha256(pins: &str, platform: &str) -> Result<String, Box<dyn Error>> {
    pins.lines()
        .filter(|line| !line.starts_with('#'))
        .map(str::split_whitespace)
        .find_map(|mut fields| {
            (fields.next() == Some(platform)).then(|| fields.next().map(str::to_owned))
        })
        .flatten()
        .ok_or_else(|| format!("{PINS} pins no ducklake extension for {platform}").into())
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
