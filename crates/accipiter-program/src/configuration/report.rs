//! Reading the configuration files and writing the report of `accipiter check` (ADM-2.10,
//! ADM-2.11).

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use toml::Table;

use super::key_path::KeyPath;
use super::problem::Problem;
use super::schema::Schema;
use super::validation::validate;

/// The final line of the report of an invalid configuration.
const INVALID: &str = "ACC_ADM_CONFIG_INVALID";

/// One line of a report: `<file>: <key>: <message> (<rule>)`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Line {
    /// The position of the file in the order given; `None` when there is no file.
    file: Option<usize>,
    /// The dotted path of the key; `None` when there is no key.
    key: Option<String>,
    /// The problem.
    problem: Problem,
}

/// The report of a configuration: valid, or the problems found, in report order.
pub struct Report {
    files: Vec<String>,
    lines: Vec<Line>,
}

impl Report {
    /// Whether the configuration is valid.
    pub fn is_valid(&self) -> bool {
        self.lines.is_empty()
    }

    /// The text of the report, every line ended by a newline. No value of the configuration
    /// appears in it (ERR-1.5).
    pub fn text(&self) -> String {
        if self.is_valid() {
            return "ok\n".to_owned();
        }
        let mut text = String::new();
        for line in &self.lines {
            let file = line
                .file
                .and_then(|index| self.files.get(index))
                .map_or("-", String::as_str);
            let key = line.key.as_deref().unwrap_or("-");
            let _ = writeln!(
                text,
                "{file}: {key}: {} ({})",
                line.problem.message(),
                line.problem.rule()
            );
        }
        text.push_str(INVALID);
        text.push('\n');
        text
    }
}

/// Read the files in the order given and validate them against the schema.
pub fn check(paths: &[PathBuf], schema: &Schema) -> Report {
    let files = paths
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();
    let mut lines = Vec::new();
    if paths.is_empty() {
        lines.push(Line {
            file: None,
            key: None,
            problem: Problem::NoConfigurationFile,
        });
    }
    let mut defined_before = BTreeSet::new();
    for (index, path) in paths.iter().enumerate() {
        match read(path) {
            Ok(table) => lines.extend(file_lines(index, &table, schema, &mut defined_before)),
            Err(problem) => lines.push(Line {
                file: Some(index),
                key: None,
                problem,
            }),
        }
    }
    Report { files, lines }
}

/// The lines of one parsed file, in report order. `defined_before` holds the keys the earlier
/// files define, and receives those of this file (ADM-2.10).
fn file_lines(
    index: usize,
    table: &Table,
    schema: &Schema,
    defined_before: &mut BTreeSet<String>,
) -> Vec<Line> {
    let validation = validate(table, schema);
    let line = |key: String, problem| Line {
        file: Some(index),
        key: Some(key),
        problem,
    };
    let mut lines: Vec<Line> = validation
        .findings
        .into_iter()
        .map(|finding| line(finding.key.text(), finding.problem))
        .collect();
    let defined: BTreeSet<String> = validation.defined.iter().map(KeyPath::text).collect();
    for key in defined.intersection(defined_before) {
        lines.push(line(key.clone(), Problem::DefinedInMoreThanOneFile));
    }
    defined_before.extend(defined);
    lines.sort_by(|left, right| {
        let left_key = left.key.as_deref().map(str::as_bytes);
        let right_key = right.key.as_deref().map(str::as_bytes);
        left_key
            .cmp(&right_key)
            .then_with(|| left.problem.message().cmp(&right.problem.message()))
    });
    lines
}

/// Read and parse one file. Neither the content nor the parser's message is kept (ERR-1.5).
fn read(path: &Path) -> Result<Table, Problem> {
    let bytes = std::fs::read(path).map_err(|_| Problem::CannotBeRead)?;
    let text = String::from_utf8(bytes).map_err(|_| Problem::NotValidToml)?;
    text.parse::<Table>().map_err(|_| Problem::NotValidToml)
}
