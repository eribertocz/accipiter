//! The checks of `expect` (CFS-3.3 to CFS-3.9), with the files it names.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use toml::{Table, Value};

use super::Problem;
use super::keys::{at, is_plain, known, optional_text, problem};
use super::step::Surroundings;
use crate::case::{Audit, Expect, Rows, Status};
use crate::csv::records;
use crate::select::is_path;
use crate::specification::Specification;

/// The keys of `expect`.
const KEYS: [&str; 10] = [
    "status",
    "rows",
    "order",
    "tolerance",
    "fingerprint",
    "document",
    "audit",
    "absent",
    "identical_to",
    "save",
];
/// The keys of `expect.audit`.
const AUDIT_KEYS: [&str; 3] = ["records", "purpose", "outcome"];
/// The start of the codes of Menura, which the registry does not list (ERR-1.3).
const MENURA_CODE: &str = "E_";

/// What the call `table`, at `place`, expects.
pub(super) fn expect(
    table: &Table,
    place: &str,
    around: &Surroundings<'_>,
    problems: &mut Vec<Problem>,
) -> Expect {
    let place = at(place, "expect");
    let Some(expect) = table.get("expect") else {
        return Expect::default();
    };
    let Some(expect) = expect.as_table() else {
        problems.push(problem(place, "not a table"));
        return Expect::default();
    };
    known(expect, &place, &KEYS, problems);
    let text = |name, problems: &mut Vec<Problem>| {
        optional_text(expect, &place, name, problems).map(str::to_owned)
    };
    Expect {
        status: status(expect, &place, around.context.specification, problems),
        rows: rows(expect, &place, &around.file.path, problems),
        fingerprint: text("fingerprint", problems).map(serde_json::Value::String),
        document: document(expect, &place, around.context.golden, problems),
        audit: audit(expect, &place, problems),
        absent: absent(expect, &place, problems),
        identical_to: text("identical_to", problems),
        save: save(expect, &place, problems),
    }
}

/// `status` is `ok`, a code of the registry or one of Menura (CFS-3.3).
fn status(
    expect: &Table,
    place: &str,
    specification: &Specification,
    problems: &mut Vec<Problem>,
) -> Status {
    let Some(code) = optional_text(expect, place, "status", problems) else {
        return Status::Ok;
    };
    let registered = specification.registered(code).cloned();
    if code != "ok" && registered.is_none() && !code.starts_with(MENURA_CODE) {
        problems.push(problem(
            at(place, "status"),
            format!("`{code}` is neither ok nor a code of the registry"),
        ));
    }
    match code {
        "ok" => Status::Ok,
        _ => Status::Error {
            code: code.to_owned(),
            registered,
        },
    }
}

/// `rows` names a CSV file next to the case `case`, whose first record names the columns
/// (CFS-3.4).
fn rows(expect: &Table, place: &str, case: &Path, problems: &mut Vec<Problem>) -> Option<Rows> {
    let is_exact = match expect.get("order").map(Value::as_str) {
        None | Some(Some("any")) => false,
        Some(Some("exact")) => true,
        Some(_) => {
            problems.push(problem(at(place, "order"), "neither any nor exact"));
            false
        }
    };
    let tolerance = match expect.get("tolerance").map(Value::as_float) {
        None => 0.0,
        Some(Some(tolerance)) if tolerance.is_finite() && tolerance >= 0.0 => tolerance,
        Some(_) => {
            problems.push(problem(at(place, "tolerance"), "not a positive float"));
            0.0
        }
    };
    let name = optional_text(expect, place, "rows", problems)?;
    let text = named_file(case.parent()?, name);
    let mut found = text.and_then(|text| records(&text)).unwrap_or_default();
    let is_table = match found.split_first() {
        None => false,
        Some((columns, rows)) => rows.iter().all(|row| row.len() == columns.len()),
    };
    if !is_table {
        let message = format!("`{name}` is not a CSV file next to the case, with its columns");
        problems.push(problem(at(place, "rows"), message));
        return None;
    }
    let columns = found.remove(0);
    Some(Rows {
        columns: columns.into_iter().map(Option::unwrap_or_default).collect(),
        rows: found,
        is_exact,
        tolerance,
    })
}

/// The text of the file `name` of `directory`, never of another directory.
fn named_file(directory: &Path, name: &str) -> Option<String> {
    is_plain(name)
        .then(|| fs::read_to_string(directory.join(name)).ok())
        .flatten()
}

/// `document` names a JSON file of `golden` (CFS-2, CFS-3.5).
fn document(
    expect: &Table,
    place: &str,
    golden: &Path,
    problems: &mut Vec<Problem>,
) -> Option<serde_json::Value> {
    let name = optional_text(expect, place, "document", problems)?;
    let (directory, file) = name.rsplit_once('/').unwrap_or((".", name));
    let is_inside = directory == "." || directory.split('/').all(is_plain);
    let text = named_file(&golden.join(directory), file).filter(|_| is_inside);
    let document = text.and_then(|text| serde_json::from_str(&text).ok());
    if document.is_none() {
        let message = format!("no JSON document conformance/golden/{name}");
        problems.push(problem(at(place, "document"), message));
    }
    document
}

/// `audit` gives the number of records, and optionally their purpose and outcome (CFS-3.6).
fn audit(expect: &Table, place: &str, problems: &mut Vec<Problem>) -> Option<Audit> {
    let place = at(place, "audit");
    let Some(audit) = expect.get("audit")?.as_table() else {
        problems.push(problem(place, "not a table"));
        return None;
    };
    known(audit, &place, &AUDIT_KEYS, problems);
    let records = audit.get("records").and_then(Value::as_integer);
    let records = records.and_then(|records| u64::try_from(records).ok());
    if records.is_none() {
        problems.push(problem(at(&place, "records"), "missing or not a number"));
    }
    let text = |name, problems: &mut Vec<Problem>| {
        optional_text(audit, &place, name, problems).map(str::to_owned)
    };
    Some(Audit {
        records: records?,
        purpose: text("purpose", problems),
        outcome: text("outcome", problems),
    })
}

/// `absent` lists texts (CFS-3.7).
fn absent(expect: &Table, place: &str, problems: &mut Vec<Problem>) -> Vec<String> {
    let Some(absent) = expect.get("absent") else {
        return Vec::new();
    };
    let texts: Option<Vec<String>> = absent.as_array().and_then(|texts| {
        let texts = texts.iter().map(|text| text.as_str().map(str::to_owned));
        texts.collect()
    });
    match texts {
        Some(texts) if !texts.is_empty() && !texts.iter().any(String::is_empty) => texts,
        _ => {
            problems.push(problem(at(place, "absent"), "not a list of texts"));
            Vec::new()
        }
    }
}

/// `save` gives the path of each variable.
fn save(expect: &Table, place: &str, problems: &mut Vec<Problem>) -> BTreeMap<String, String> {
    let place = at(place, "save");
    let Some(save) = expect.get("save") else {
        return BTreeMap::new();
    };
    let Some(save) = save.as_table() else {
        problems.push(problem(place, "not a table"));
        return BTreeMap::new();
    };
    let mut paths = BTreeMap::new();
    for (name, path) in save {
        match path.as_str().filter(|path| is_path(path)) {
            Some(path) => {
                paths.insert(name.clone(), path.to_owned());
            }
            None => problems.push(problem(at(&place, name), "not a path such as $.ticket")),
        }
    }
    paths
}
