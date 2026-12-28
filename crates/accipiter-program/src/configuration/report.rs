//! Reading the configuration files and writing the report of `accipiter check` (ADM-2.9 to
//! ADM-2.11).

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::PathBuf;

use super::form::form_findings;
use super::key_path::KeyPath;
use super::merged::Merged;
use super::positions::{ReadFile, read};
use super::problem::Problem;
use super::revocations::revoked_signing_key;
use super::schema::Schema;
use super::secret_files::{self, SecretFile, take_files};
use super::settings::{Configuration, build};
use super::validation::validate;

/// The final line of the report of an invalid configuration.
const INVALID: &str = "ACC_ADM_CONFIG_INVALID";

/// The key a budget that is exceeded is reported on (LIM-2.6).
const MEMORY_BUDGET: &str = "limits.total_memory_budget";

/// One line of a report: `<file>:<line>: <key>: <message> (<rule>)`, without `:<line>` when the
/// problem is not written on a line (ADM-2.11, ADM-2.11a).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The position of the file in the order given; `None` when there is no file.
    pub file: Option<usize>,
    /// The line of the file where the key is written, from 1; `None` when it is absent.
    pub at: Option<usize>,
    /// The dotted path of the key; `None` when there is no key.
    pub key: Option<String>,
    /// The problem.
    pub problem: Problem,
}

/// The report of a configuration: valid, or the problems found, in report order.
#[derive(Debug)]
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
            let written = line.at.map_or_default(|number| format!(":{number}"));
            let key = line.key.as_deref().unwrap_or("-");
            let _ = writeln!(
                text,
                "{file}{written}: {key}: {} ({})",
                line.problem.message(),
                line.problem.rule()
            );
        }
        text.push_str(INVALID);
        text.push('\n');
        text
    }
}

/// Read the files in the order given, validate them, then read the file of every secret named by
/// its path and check its content for its use (ADM-10.5): the report of `accipiter check`.
pub fn check(paths: &[PathBuf], schema: &Schema) -> Report {
    let configuration = match load_within_memory(paths, schema) {
        Ok(configuration) => configuration,
        Err(report) => return report,
    };
    let lines = secret_files::problems(&configuration.secret_files, &configuration.door)
        .into_iter()
        .map(|(secret, code)| Line {
            file: Some(secret.file),
            at: secret.line,
            key: Some(secret.key.clone()),
            problem: Problem::Secret(code),
        })
        .collect();
    Report {
        files: names(paths),
        lines: ordered(lines),
    }
}

/// The files as given.
fn names(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect()
}

/// Reads the configuration as [`load`] does, then checks that the memory it declares is within its
/// budget: `accipiter check` tells what `serve` would stop with (LIM-2.6).
///
/// # Errors
///
/// As [`load`], and the [`Report`] of a budget that is exceeded.
pub fn load_within_memory(paths: &[PathBuf], schema: &Schema) -> Result<Configuration, Report> {
    let (configuration, merged) = load_merged(paths, schema)?;
    if !configuration.limits.memory.is_exceeded() {
        return Ok(configuration);
    }
    let found = vec![(MEMORY_BUDGET.to_owned(), Problem::MemoryBudget)];
    Err(Report {
        files: names(paths),
        lines: merged.lines(found),
    })
}

/// Reads the configuration as [`load_without_secrets`] does, then checks whether a revocation names
/// the receipt signing key, which is read only when there is one (RCP-4.6b).
///
/// # Errors
///
/// The [`Report`] of every problem found at the first stage that finds one.
pub fn load(paths: &[PathBuf], schema: &Schema) -> Result<Configuration, Report> {
    load_merged(paths, schema).map(|(configuration, _)| configuration)
}

/// What [`load`] reads, with the merged files, which name the file of each key.
fn load_merged(paths: &[PathBuf], schema: &Schema) -> Result<(Configuration, Merged), Report> {
    let (configuration, merged) = build_all(paths, schema)?;
    let found = revoked_signing_key(&configuration);
    if found.is_empty() {
        return Ok((configuration, merged));
    }
    Err(Report {
        files: names(paths),
        lines: ordered(merged.lines(found)),
    })
}

/// Read the files in the order given, validate them and build the settings, reading no secret.
///
/// The schema comes first (ADM-2.9, ADM-2.10); only when it finds no problem are the required
/// keys and the enumerations checked, then the constraints of IDN-2, IDN-12 and API-2.
///
/// # Errors
///
/// The [`Report`] of every problem found at the first stage that finds one.
pub fn load_without_secrets(paths: &[PathBuf], schema: &Schema) -> Result<Configuration, Report> {
    build_all(paths, schema).map(|(configuration, _)| configuration)
}

/// The settings of the files, with the merged files, which name the file of each key.
fn build_all(paths: &[PathBuf], schema: &Schema) -> Result<(Configuration, Merged), Report> {
    let invalid = |lines| Report {
        files: names(paths),
        lines: ordered(lines),
    };
    let mut files = read_all(paths, schema).map_err(invalid)?;
    let secret_files: Vec<SecretFile> = files
        .iter_mut()
        .enumerate()
        .flat_map(|(index, file)| take_files(file, schema.root(), index))
        .collect();
    let mut merged = Merged::new(files);
    let default_choices = merged.take_defaults();
    let found = form_findings(merged.table());
    if !found.is_empty() {
        return Err(invalid(merged.lines(found)));
    }
    let mut configuration = build(merged.table()).map_err(|found| invalid(merged.lines(found)))?;
    configuration.secret_files = secret_files;
    configuration.default_choices = default_choices;
    Ok((configuration, merged))
}

/// The parsed files, or the problems of the schema (ADM-2.9, ADM-2.10).
fn read_all(paths: &[PathBuf], schema: &Schema) -> Result<Vec<ReadFile>, Vec<Line>> {
    let mut lines = Vec::new();
    if paths.is_empty() {
        lines.push(Line {
            file: None,
            at: None,
            key: None,
            problem: Problem::NoConfigurationFile,
        });
    }
    let mut files = Vec::new();
    let mut defined_before = BTreeSet::new();
    for (index, path) in paths.iter().enumerate() {
        match read(path) {
            Ok(file) => {
                lines.extend(file_lines(index, &file, schema, &mut defined_before));
                files.push(file);
            }
            Err(unreadable) => lines.push(Line {
                file: Some(index),
                at: unreadable.line,
                key: None,
                problem: unreadable.problem,
            }),
        }
    }
    if lines.is_empty() {
        Ok(files)
    } else {
        Err(lines)
    }
}

/// `lines` in report order: by file, in the order given, then by key (ADM-2.11).
fn ordered(mut lines: Vec<Line>) -> Vec<Line> {
    lines.sort_by(|left, right| {
        let left_key = left.key.as_deref().map(str::as_bytes);
        let right_key = right.key.as_deref().map(str::as_bytes);
        left.file
            .cmp(&right.file)
            .then_with(|| left_key.cmp(&right_key))
            .then_with(|| left.problem.message().cmp(&right.problem.message()))
    });
    lines.dedup();
    lines
}

/// The lines of one parsed file. `defined_before` holds the keys the earlier files define, and
/// receives those of this file (ADM-2.10).
fn file_lines(
    index: usize,
    file: &ReadFile,
    schema: &Schema,
    defined_before: &mut BTreeSet<String>,
) -> Vec<Line> {
    let validation = validate(&file.table, schema);
    let line = |key: String, problem| Line {
        file: Some(index),
        at: file.positions.line(&key),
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
    lines
}
