//! The checks of the case format (CFS-2.1, CFS-3): every key is known and holds what the format
//! states. Each problem names the field it is in; the report adds the file (FLU-13.5).

mod action;
mod expect;
mod keys;
mod step;

use std::fmt;
use std::path::Path;

use toml::{Table, Value};

use crate::case::{Case, Door, Doors};
use crate::clock::instant;
use crate::discover::{CaseFile, Location};
use crate::specification::Specification;
use crate::version::Version;
use keys::{fixture, known, problem, text};
use step::steps;

/// The keys of a case (CFS-3).
const KEYS: [&str; 10] = [
    "id", "rules", "rows", "since", "config", "model", "data", "clock", "doors", "steps",
];

/// The configuration of a case that names none.
const DEFAULT_CONFIG: &str = "default";

/// One way in which a case does not meet the format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// The field, for example `since` or `steps[2].do`; `file` for the file as a whole.
    pub field: String,
    /// What is wrong with it.
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.field, self.message)
    }
}

/// A case file that does not meet the format, with what could be read of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid {
    /// The `id`, if it is a string.
    pub id: Option<String>,
    /// The rules that are strings.
    pub rules: Vec<String>,
    /// Every problem found, in the order of the fields.
    pub problems: Vec<Problem>,
}

/// What a case is checked against.
#[derive(Debug, Clone, Copy)]
pub struct Context<'a> {
    /// The rules, the codes and the version.
    pub specification: &'a Specification,
    /// The directory `conformance/fixtures`.
    pub fixtures: &'a Path,
    /// The directory `conformance/golden`, which holds the expected documents.
    pub golden: &'a Path,
}

/// Check the text of one case file and return the case it describes.
///
/// # Errors
///
/// An [`Invalid`] with every problem found, when the case does not meet the format.
pub fn validate(file: &CaseFile, text: &str, context: Context<'_>) -> Result<Case, Invalid> {
    let table: Table = text.parse().map_err(|error: toml::de::Error| Invalid {
        id: None,
        rules: Vec::new(),
        problems: vec![problem("file", format!("not TOML: {}", error.message()))],
    })?;
    let mut problems = Vec::new();
    known(&table, "", &KEYS, &mut problems);
    let id = id(&table, file, &mut problems);
    let rules = rules(&table, file, context.specification, &mut problems);
    rows_covered(&table, &mut problems);
    let since = since(&table, &mut problems);
    let clock = clock(&table, &mut problems);
    let fixtures = context.fixtures;
    let config = fixture(&table, "config", "configs", fixtures, &mut problems);
    let model = fixture(&table, "model", "models", fixtures, &mut problems);
    let data = fixture(&table, "data", "data", fixtures, &mut problems);
    let doors = doors(&table, &mut problems);
    let steps = steps(&table, file, doors.as_ref(), context, &mut problems);
    match (id, since, clock, doors) {
        (Some(id), Some(since), Some(clock), Some(doors)) if problems.is_empty() => Ok(Case {
            id,
            rules,
            since,
            config: config.unwrap_or_else(|| DEFAULT_CONFIG.to_owned()),
            model,
            data,
            clock,
            doors,
            steps,
        }),
        (id, _, _, _) => Err(Invalid {
            id,
            rules,
            problems,
        }),
    }
}

fn id(table: &Table, file: &CaseFile, problems: &mut Vec<Problem>) -> Option<String> {
    let id = text(table, "id", problems)?;
    if id != file.stem {
        problems.push(problem(
            "id",
            format!("`{id}` differs from the file name `{}`", file.stem),
        ));
    }
    Some(id.to_owned())
}

fn rules(
    table: &Table,
    file: &CaseFile,
    specification: &Specification,
    problems: &mut Vec<Problem>,
) -> Vec<String> {
    let Some(Value::Array(values)) = table.get("rules") else {
        problems.push(problem("rules", "missing or not a list"));
        return Vec::new();
    };
    if values.is_empty() {
        problems.push(problem("rules", "lists no rule"));
    }
    let rules: Vec<String> = values
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    if rules.len() != values.len() {
        problems.push(problem("rules", "an entry is not a string"));
    }
    for rule in rules.iter().filter(|rule| !specification.has_rule(rule)) {
        problems.push(problem(
            "rules",
            format!("`{rule}` is not a rule of spec/INDEX.md"),
        ));
    }
    if let (Location::Area(area), Some(first)) = (&file.location, rules.first()) {
        let expected = area_of(first);
        if *area != expected {
            problems.push(problem(
                "rules",
                format!("area `{area}` differs from `{expected}`, the area of {first}"),
            ));
        }
    }
    rules
}

/// The area of a rule: its prefix in lower case, or the full word of a prefix that Windows
/// reserves as a file name (CFS-2.1).
fn area_of(rule: &str) -> String {
    let prefix = rule.split('-').next().unwrap_or(rule).to_ascii_lowercase();
    if prefix == "con" {
        "contract".to_owned()
    } else {
        prefix
    }
}

fn since(table: &Table, problems: &mut Vec<Problem>) -> Option<Version> {
    let since = text(table, "since", problems)?;
    let version = Version::parse(since);
    if version.is_none() {
        problems.push(problem(
            "since",
            format!("`{since}` is not a version x.y.z"),
        ));
    }
    version
}

/// `rows`, if present, lists identifiers (CFS-3.12); that each one exists is checked by
/// `rule-coverage` (CFS-4.6).
fn rows_covered(table: &Table, problems: &mut Vec<Problem>) {
    let Some(rows) = table.get("rows") else {
        return;
    };
    let is_list = rows
        .as_array()
        .is_some_and(|rows| !rows.is_empty() && rows.iter().all(Value::is_str));
    if !is_list {
        problems.push(problem("rows", "not a list of row identifiers"));
    }
}

/// The clock is an RFC 3339 instant in UTC (CFS-3.11).
fn clock(table: &Table, problems: &mut Vec<Problem>) -> Option<i128> {
    let clock = text(table, "clock", problems)?;
    let found = instant(clock);
    if found.is_none() {
        problems.push(problem(
            "clock",
            format!("`{clock}` is not an RFC 3339 UTC instant"),
        ));
    }
    found
}

fn doors(table: &Table, problems: &mut Vec<Problem>) -> Option<Doors> {
    let invalid = || problem("doors", "neither \"all\" nor a list from api, mcp and sql");
    match table.get("doors") {
        None => problems.push(problem("doors", "missing")),
        Some(Value::String(all)) if all == "all" => return Some(Doors::All),
        Some(Value::Array(names)) if !names.is_empty() => {
            let doors: Option<Vec<Door>> = names
                .iter()
                .map(|name| name.as_str().and_then(Door::from_name))
                .collect();
            match doors {
                Some(doors) => return Some(Doors::Listed(doors)),
                None => problems.push(invalid()),
            }
        }
        Some(_) => problems.push(invalid()),
    }
    None
}
