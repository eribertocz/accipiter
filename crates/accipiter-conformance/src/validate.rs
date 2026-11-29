//! The checks of the case format (CFS-2.1, CFS-3). Each problem names the field it is in; the
//! report adds the file (FLU-13.5).

use std::fmt;
use std::path::Path;

use accipiter_contracts::Timestamp;
use toml::{Table, Value};

use crate::case::{Action, Case, Door, Doors, Step};
use crate::discover::{CaseFile, Location};
use crate::specification::Specification;
use crate::version::Version;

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
    let id = id(&table, file, &mut problems);
    let rules = rules(&table, file, context.specification, &mut problems);
    let since = since(&table, &mut problems);
    clock(&table, &mut problems);
    check_fixtures(&table, context.fixtures, &mut problems);
    let doors = doors(&table, &mut problems);
    let steps = steps(&table, context.specification, &mut problems);
    match (id, since, doors) {
        (Some(id), Some(since), Some(doors)) if problems.is_empty() => Ok(Case {
            id,
            rules,
            since,
            doors,
            steps,
        }),
        (id, _, _) => Err(Invalid {
            id,
            rules,
            problems,
        }),
    }
}

fn problem(field: impl Into<String>, message: impl Into<String>) -> Problem {
    Problem {
        field: field.into(),
        message: message.into(),
    }
}

/// The string at `field`, or a problem if it is missing or not a string.
fn text<'a>(table: &'a Table, field: &str, problems: &mut Vec<Problem>) -> Option<&'a str> {
    match table.get(field) {
        None => problems.push(problem(field, "missing")),
        Some(Value::String(value)) => return Some(value),
        Some(_) => problems.push(problem(field, "not a string")),
    }
    None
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

/// The clock is an RFC 3339 instant in UTC (CFS-3.11).
fn clock(table: &Table, problems: &mut Vec<Problem>) {
    let Some(clock) = text(table, "clock", problems) else {
        return;
    };
    let utc = clock.ends_with('Z') || clock.ends_with('z');
    if !utc || Timestamp::try_from(clock.to_owned()).is_err() {
        problems.push(problem(
            "clock",
            format!("`{clock}` is not an RFC 3339 UTC instant"),
        ));
    }
}

/// `config`, `model` and `data` are optional; each names a fixture that exists.
fn check_fixtures(table: &Table, fixtures: &Path, problems: &mut Vec<Problem>) {
    let kinds = [
        ("config", "configs", ".toml"),
        ("model", "models", ""),
        ("data", "data", ""),
    ];
    for (field, directory, extension) in kinds {
        if table.get(field).is_none() {
            continue;
        }
        let Some(name) = text(table, field, problems) else {
            continue;
        };
        let plain = !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\']);
        let path = fixtures.join(directory).join(format!("{name}{extension}"));
        let exists = if extension.is_empty() {
            path.is_dir()
        } else {
            path.is_file()
        };
        if !plain || !exists {
            problems.push(problem(
                field,
                format!("no fixture conformance/fixtures/{directory}/{name}{extension}"),
            ));
        }
    }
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

fn steps(table: &Table, specification: &Specification, problems: &mut Vec<Problem>) -> Vec<Step> {
    let Some(Value::Array(values)) = table.get("steps") else {
        problems.push(problem("steps", "missing or not a list of tables"));
        return Vec::new();
    };
    if values.is_empty() {
        problems.push(problem("steps", "lists no step"));
    }
    let mut steps = Vec::new();
    for (index, value) in values.iter().enumerate() {
        let field = format!("steps[{index}]");
        match value {
            Value::Table(step_table) => {
                steps.extend(step(step_table, &field, problems));
                expect(step_table, &field, specification, problems);
            }
            _ => problems.push(problem(field, "not a table")),
        }
    }
    steps
}

/// A step is a `call` or a `do` from the closed list, never both (CFS-3.2).
fn step(table: &Table, field: &str, problems: &mut Vec<Problem>) -> Option<Step> {
    match (table.get("call"), table.get("do")) {
        (Some(_), Some(_)) => problems.push(problem(field, "has both call and do")),
        (None, None) => problems.push(problem(field, "has neither call nor do")),
        (Some(Value::String(call)), None) => return Some(Step::Call(call.clone())),
        (None, Some(Value::String(action))) => match Action::from_name(action) {
            Some(action) => return Some(Step::Action(action)),
            None => problems.push(problem(
                format!("{field}.do"),
                format!("`{action}` is not an environment action of CFS-3.2"),
            )),
        },
        (Some(_), None) => problems.push(problem(format!("{field}.call"), "not a string")),
        (None, Some(_)) => problems.push(problem(format!("{field}.do"), "not a string")),
    }
    None
}

/// `expect.status` is `ok` or a code of the registry (CFS-3.3).
fn expect(table: &Table, field: &str, specification: &Specification, problems: &mut Vec<Problem>) {
    let Some(expect) = table.get("expect") else {
        return;
    };
    let Some(expect) = expect.as_table() else {
        problems.push(problem(format!("{field}.expect"), "not a table"));
        return;
    };
    let field = format!("{field}.expect.status");
    match expect.get("status") {
        None => {}
        Some(Value::String(status)) if status == "ok" || specification.has_code(status) => {}
        Some(Value::String(status)) => problems.push(problem(
            field,
            format!("`{status}` is neither ok nor a code of the registry"),
        )),
        Some(_) => problems.push(problem(field, "not a string")),
    }
}
