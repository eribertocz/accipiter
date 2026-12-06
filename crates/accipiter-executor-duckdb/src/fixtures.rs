//! Test data for the tests of other crates: a `DuckDB` database file created from a script.
//! Only tests enable this module, with the feature `fixtures`: those of `accipiter-worker`
//! and the end-to-end test of the request path in `accipiter-program`; the program itself never
//! does. It lives here because only this crate names the engine (ENG-1.5).

use std::path::Path;

use duckdb::{Config, Connection};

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
