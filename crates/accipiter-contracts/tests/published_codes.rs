//! ERR-1.4: a published code never changes meaning and is never reused. The registry as the
//! tags `v0.1.0` and `v0.2.0` published it, copied once into
//! `conformance/golden/error-codes/published.json`, is compared with the registry of today; no
//! test reads git.
//!
//! The copy records every real class, not the generator's defects. The generator of `v0.2.0`
//! read the message table of ERR-1.10 as a code table and added the class part
//! `Event (no error to the client)` to every code of that table (#276). That part was never a
//! class of those codes, so it is removed from the 14 codes of `v0.2.0` that also have their real
//! class. The four codes of the cache family, whose only class is that event, keep it.

#![cfg(test)]

use std::collections::BTreeMap;
use std::path::Path;

use accipiter_contracts::codes::ErrorCode;
use serde_json::Value;

fn specification(relative: &str) -> String {
    let specification = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec");
    std::fs::read_to_string(specification.join(relative)).unwrap()
}

/// The code and the second cell of every table row of `text` whose first cell is a code.
fn code_rows(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let cells: Vec<&str> = line.trim().trim_matches('|').split('|').collect();
            let code = cells.first()?.trim().strip_prefix('`')?.strip_suffix('`')?;
            let class = cells.get(1)?.trim().to_owned();
            code.starts_with("ACC_").then(|| (code.to_owned(), class))
        })
        .collect()
}

/// The parts of a class cell, which a later version may extend but not change.
fn class_parts(cell: &str) -> Vec<String> {
    cell.split(';').map(|part| part.trim().to_owned()).collect()
}

fn published() -> BTreeMap<String, Vec<Value>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance/golden/error-codes/published.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn messages() -> BTreeMap<String, String> {
    let text = specification("behavior/errors.md");
    let start = text.find("**ERR-1.10.**").unwrap();
    let end = text[start..].find("## ERR-2").unwrap() + start;
    code_rows(&text[start..end])
}

#[test]
fn err_1_4_every_published_code_keeps_its_class_and_message() {
    let registry = code_rows(&specification("reference/error-codes.md"));
    let messages = messages();
    let published = published();
    assert_eq!(
        published.keys().map(String::as_str).collect::<Vec<_>>(),
        ["v0.1.0", "v0.2.0"]
    );
    for (tag, codes) in &published {
        assert!(codes.len() > 100, "{tag}");
        for entry in codes {
            let code = entry["code"].as_str().unwrap();
            let class = registry
                .get(code)
                .unwrap_or_else(|| panic!("{code} of {tag} is no longer in the registry"));
            let today = class_parts(class);
            for part in class_parts(entry["class"].as_str().unwrap()) {
                assert!(
                    today.contains(&part),
                    "{code} of {tag}: {part} became {class}"
                );
            }
            if let Some(message) = entry.get("message").and_then(Value::as_str) {
                assert_eq!(
                    messages.get(code).map(String::as_str),
                    Some(message),
                    "{code}"
                );
                if let Some(variant) = ErrorCode::from_text(code) {
                    assert_eq!(variant.message(), message, "{code}");
                }
            }
        }
    }
}
