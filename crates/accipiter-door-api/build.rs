//! Converts the API description `spec/doors/api/openapi.yaml` to JSON at build time, with every
//! `$ref` to another file replaced by the schema it names, so that one document is served and
//! embedded in the binary (API-8.1, TEC-5.2). The build fails on YAML outside the subset of
//! `build/yaml.rs`.

#[path = "build/yaml.rs"]
mod yaml;

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// The description, relative to this crate.
const DESCRIPTION: &str = "../../spec/doors/api/openapi.yaml";

fn main() -> Result<(), Box<dyn Error>> {
    let crate_directory = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR")?);
    let description = crate_directory.join(DESCRIPTION);
    println!("cargo::rerun-if-changed={}", description.display());
    println!("cargo::rerun-if-changed=build/yaml.rs");
    let text = fs::read_to_string(&description)?;
    let mut document = yaml::parse(&text).map_err(|message| format!("openapi.yaml: {message}"))?;
    let base = description
        .parent()
        .ok_or("the description has no directory")?;
    bundle(&mut document, base)?;
    let output = PathBuf::from(std::env::var("OUT_DIR")?).join("openapi.json");
    fs::write(output, serde_json::to_vec(&document)?)?;
    Ok(())
}

/// Replaces in `value` every object `{"$ref": "<file>"}` naming another file, relative to
/// `base`, by the JSON content of that file, itself bundled.
fn bundle(value: &mut Value, base: &Path) -> Result<(), Box<dyn Error>> {
    match value {
        Value::Object(members) => {
            if let Some(Value::String(reference)) = members.get("$ref")
                && !reference.starts_with('#')
            {
                if members.len() != 1 {
                    return Err(format!("$ref {reference} has siblings").into());
                }
                let file = base.join(reference);
                println!("cargo::rerun-if-changed={}", file.display());
                let mut content: Value = serde_json::from_str(&fs::read_to_string(&file)?)?;
                let directory = file.parent().ok_or("a schema has no directory")?;
                bundle(&mut content, directory)?;
                *value = content;
                return Ok(());
            }
            for member in members.values_mut() {
                bundle(member, base)?;
            }
        }
        Value::Array(items) => {
            for item in items {
                bundle(item, base)?;
            }
        }
        _ => {}
    }
    Ok(())
}
