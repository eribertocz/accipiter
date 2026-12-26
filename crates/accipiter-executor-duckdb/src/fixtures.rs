//! Test data for the tests of other crates: a `DuckDB` database file, or a `DuckLake` catalog
//! with a `DuckDB` or a `SQLite` metadata file, created from a script. Only what tests enables this
//! module, with the feature `fixtures`: the tests of `accipiter-worker` and of
//! `accipiter-program`, and the load test of `accipiter-benchmarks`; the program itself never
//! does. It lives here because only this crate names the engine (ENG-1.5).

use std::path::Path;

use duckdb::{Config, Connection};

/// The target of every metric observation (OPS-5.4), for the tests of `accipiter-worker`,
/// which may depend on no crate but this one (ENG-2).
pub use accipiter_contracts::telemetry::METRIC_TARGET;

use crate::embedded::{DUCKLAKE, EmbeddedExtension, SQLITE};
use crate::engine::literal;

/// A fixture could not be created; it carries the message of the engine, for the test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixtureError(pub String);

/// Creates the database file `file`, attaches each `(name, file)` of `attached` under its
/// name, runs `script`, and closes them all. Nothing of the executor's preparation applies: this
/// is test data, not an execution. No extension is ever installed or loaded automatically, so
/// creating a fixture never reaches the network nor leaves an extension behind (EXD-2.3).
///
/// # Errors
///
/// [`FixtureError`] with the message of the first statement that fails.
pub fn create_database(
    file: &Path,
    attached: &[(&str, &Path)],
    script: &str,
) -> Result<(), FixtureError> {
    let failure = |error: duckdb::Error| FixtureError(error.to_string());
    let config = Config::default()
        .with("autoinstall_known_extensions", "false")
        .and_then(|config| config.with("autoload_known_extensions", "false"))
        .map_err(failure)?;
    let connection = Connection::open_with_flags(file, config).map_err(failure)?;
    for (name, path) in attached {
        let statement = format!(
            "ATTACH '{}' AS \"{}\"",
            path.to_string_lossy().replace('\'', "''"),
            name.replace('"', "\"\"")
        );
        connection.execute_batch(&statement).map_err(failure)?;
    }
    connection.execute_batch(script).map_err(failure)?;
    connection.close().map_err(|(_, error)| failure(error))
}

/// Attaches, for writing, the `DuckLake` catalog whose metadata file is the `DuckDB` file
/// `metadata` under the name `lake`, creating it when it does not exist, with its data files in
/// `data_path` when given; runs `script`, in which each statement commits a snapshot; and
/// returns the identifier of the latest snapshot. Data are never inlined in the metadata, so
/// every snapshot that adds rows writes a data file. The signed `ducklake` extension embedded in
/// the binary is written to `extension_directory`, unless an earlier call wrote it there, and
/// loaded from there, as a worker does (EXD-2.4); nothing is downloaded. A loaded extension is
/// never unloaded, so its file is never written again while the process lives.
///
/// # Errors
///
/// [`FixtureError`] with the message of the first statement that fails.
pub fn write_ducklake(
    metadata: &Path,
    data_path: Option<&Path>,
    extension_directory: &Path,
    script: &str,
) -> Result<u64, FixtureError> {
    let location = format!("ducklake:{}", metadata.to_string_lossy());
    write_catalog(
        &location,
        data_path,
        extension_directory,
        &[DUCKLAKE],
        script,
    )
}

/// [`write_ducklake`] for a catalog whose metadata file is the `SQLite` file `metadata`,
/// `ducklake:sqlite:<file>` (Mergus profile `shared`): the signed `sqlite` extension is written
/// and loaded as well (EXD-2.4, decision 0103).
///
/// # Errors
///
/// [`FixtureError`] with the message of the first statement that fails.
pub fn write_sqlite_ducklake(
    metadata: &Path,
    data_path: Option<&Path>,
    extension_directory: &Path,
    script: &str,
) -> Result<u64, FixtureError> {
    let location = format!("ducklake:sqlite:{}", metadata.to_string_lossy());
    write_catalog(
        &location,
        data_path,
        extension_directory,
        &[DUCKLAKE, SQLITE],
        script,
    )
}

/// Loads `extensions` from `extension_directory`, attaches the catalog `location` for writing
/// under the name `lake`, runs `script` and returns the latest snapshot.
fn write_catalog(
    location: &str,
    data_path: Option<&Path>,
    extension_directory: &Path,
    extensions: &[EmbeddedExtension],
    script: &str,
) -> Result<u64, FixtureError> {
    let config = Config::default()
        .with("autoinstall_known_extensions", "false")
        .and_then(|config| config.with("autoload_known_extensions", "false"))
        .map_err(failure)?;
    let connection = Connection::open_in_memory_with_flags(config).map_err(failure)?;
    for extension in extensions {
        let file = extension.path_in(extension_directory);
        if !file.exists() {
            extension
                .write_checked(extension_directory)
                .map_err(|written| FixtureError(format!("{written:?}")))?;
        }
        connection
            .execute_batch(&format!("LOAD {};", literal(&file.to_string_lossy())))
            .map_err(failure)?;
    }
    let data_path = data_path.map_or_else(String::new, |path| {
        format!(", DATA_PATH {}", literal(&path.to_string_lossy()))
    });
    connection
        .execute_batch(&format!(
            "ATTACH {} AS lake (DATA_INLINING_ROW_LIMIT 0{data_path});",
            literal(location),
        ))
        .map_err(failure)?;
    connection.execute_batch(script).map_err(failure)?;
    let latest = connection
        .query_row(
            "SELECT max(snapshot_id) FROM ducklake_snapshots('lake')",
            [],
            |row| row.get::<_, i64>(0),
        )
        .map_err(failure)?;
    connection.execute_batch("DETACH lake").map_err(failure)?;
    u64::try_from(latest).map_err(|error| FixtureError(error.to_string()))
}

/// The message of an error of the engine, for the test.
#[allow(
    clippy::needless_pass_by_value,
    reason = "used as the argument of `map_err`"
)]
fn failure(error: duckdb::Error) -> FixtureError {
    FixtureError(error.to_string())
}
