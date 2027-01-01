//! The configuration file of a replica: that of the case, with the places of the run in its
//! `${name}` (CFS-2).

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::failure::Failure;
use crate::select::{Variables, replaced};

/// The ports of the doors of a replica.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ports {
    /// That of the API door.
    pub api: u16,
    /// That of the MCP door.
    pub mcp: u16,
}

/// The text of the configuration `name` of `fixtures`, for the replica whose directory is `root`.
///
/// Its variables are `${root}`, `${api_port}`, `${mcp_port}`, `${telemetry_port}` and
/// `${issuer_<id>}`, the address of each issuer.
///
/// # Errors
///
/// [`Failure`] when the file cannot be read or names another variable.
pub fn configuration(
    fixtures: &Path,
    name: &str,
    root: &Path,
    ports: Ports,
    telemetry: u16,
    issuers: impl Iterator<Item = (&'static str, String)>,
) -> Result<String, Failure> {
    let what = format!("read the configuration `{name}`");
    let file = fixtures.join("configs").join(format!("{name}.toml"));
    let text = fs::read_to_string(file).map_err(|error| Failure::new(&what, error))?;
    let mut variables = Variables::from([
        ("root".to_owned(), json!(slashes(root))),
        ("api_port".to_owned(), json!(ports.api)),
        ("mcp_port".to_owned(), json!(ports.mcp)),
        ("telemetry_port".to_owned(), json!(telemetry)),
    ]);
    variables.extend(issuers.map(|(id, address)| (format!("issuer_{id}"), json!(address))));
    match replaced(&Value::String(text), &variables) {
        Ok(Value::String(text)) => Ok(text),
        Ok(_) => Err(Failure::new(what, "it is not a configuration")),
        Err(name) => Err(Failure::new(what, format!("`{name}` is not a variable"))),
    }
}

/// `path` with `/` on every platform, as a configuration writes it.
fn slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}
