//! Running the cases and the suite report (CFS-4.4, CFS-6.2, CFS-6.3).
//!
//! The report lists every case once, sorted by identifier and then by file, so the order in
//! which cases are found or run changes nothing (CFS-3.10). Only a failure prints its detail
//! (FLU-13.5).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::case::{Case, Step};
use crate::discover::CaseFile;
use crate::services::Services;
use crate::validate::{Context, validate};
use crate::version::Version;

/// The outcome of one case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The case passed.
    Pass,
    /// The case failed, with one line of detail per reason.
    Fail(Vec<String>),
    /// The case is due in a later version (CFS-4.4).
    Pending,
}

/// The result of one case file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseResult {
    /// The case `id`, or the file name when the `id` cannot be read.
    pub label: String,
    /// The file, from the repository root.
    pub file: String,
    /// The rules the case lists.
    pub rules: Vec<String>,
    /// The outcome.
    pub outcome: Outcome,
}

/// The suite report: every case with its outcome and its rules (CFS-6.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    results: Vec<CaseResult>,
}

impl Report {
    /// A report of these results, in the order of their identifiers.
    #[must_use]
    pub fn new(mut results: Vec<CaseResult>) -> Self {
        results.sort_by(|left, right| (&left.label, &left.file).cmp(&(&right.label, &right.file)));
        Self { results }
    }

    /// The results, sorted.
    #[must_use]
    pub fn results(&self) -> &[CaseResult] {
        &self.results
    }

    /// The report restricted to the case `id`, or `None` if no case has it (CFS-6.2).
    #[must_use]
    pub fn only(&self, id: &str) -> Option<Self> {
        let results: Vec<CaseResult> = self
            .results
            .iter()
            .filter(|result| result.label == id)
            .cloned()
            .collect();
        (!results.is_empty()).then(|| Self::new(results))
    }

    /// Whether any case failed.
    #[must_use]
    pub fn failed(&self) -> bool {
        self.results
            .iter()
            .any(|result| matches!(result.outcome, Outcome::Fail(_)))
    }

    /// One line per case, the detail of each failure, and a final count line.
    #[must_use]
    pub fn text(&self) -> String {
        let mut text = String::new();
        let mut counts = [0_usize; 3];
        for result in &self.results {
            let [passed, failed, pending] = &mut counts;
            let (word, count) = match result.outcome {
                Outcome::Pass => ("pass", passed),
                Outcome::Fail(_) => ("fail", failed),
                Outcome::Pending => ("pending", pending),
            };
            *count += 1;
            let _ = writeln!(
                text,
                "{word} {} ({})",
                result.label,
                result.rules.join(", ")
            );
            if let Outcome::Fail(details) = &result.outcome {
                for detail in details {
                    let _ = writeln!(text, "  {}: {detail}", result.file);
                }
            }
        }
        let [passed, failed, pending] = counts;
        let total = self.results.len();
        let _ = writeln!(
            text,
            "{total} cases: {passed} pass, {failed} fail, {pending} pending"
        );
        text
    }
}

/// Run every case file and return the report.
#[must_use]
pub fn run_suite(files: &[CaseFile], context: Context<'_>) -> Report {
    let version = context.specification.version();
    let mut cases = Vec::new();
    let mut results = Vec::new();
    for file in files {
        match std::fs::read_to_string(&file.path) {
            Err(_) => results.push(failure(
                file,
                None,
                Vec::new(),
                vec!["cannot be read".to_owned()],
            )),
            Ok(text) => match validate(file, &text, context) {
                Ok(case) => cases.push((file, case)),
                Err(invalid) => {
                    let details = invalid.problems.iter().map(ToString::to_string).collect();
                    results.push(failure(file, invalid.id, invalid.rules, details));
                }
            },
        }
    }
    let due: Vec<&Case> = cases
        .iter()
        .map(|(_, case)| case)
        .filter(|case| case.since <= version)
        .collect();
    let services = Services::start(&due);
    for (file, case) in &cases {
        results.push(CaseResult {
            label: case.id.clone(),
            file: file.name.clone(),
            rules: case.rules.clone(),
            outcome: run_case(case, version),
        });
    }
    services.stop();
    mark_duplicates(&mut results);
    Report::new(results)
}

/// The outcome of a valid case in the version in progress. No function of the core and no
/// environment action exists in 0.1.0, so a due case fails.
#[must_use]
pub fn run_case(case: &Case, version: Version) -> Outcome {
    if case.since > version {
        return Outcome::Pending;
    }
    let reason = match case.steps.iter().find(|step| matches!(step, Step::Call(_))) {
        Some(Step::Call(call)) => format!("call not available in this version: `{call}`"),
        _ => "environment action not available in this version".to_owned(),
    };
    Outcome::Fail(vec![reason])
}

fn failure(
    file: &CaseFile,
    id: Option<String>,
    rules: Vec<String>,
    details: Vec<String>,
) -> CaseResult {
    CaseResult {
        label: id.unwrap_or_else(|| file.name.clone()),
        file: file.name.clone(),
        rules,
        outcome: Outcome::Fail(details),
    }
}

/// Two files with the same `id` both fail, each naming the other.
fn mark_duplicates(results: &mut [CaseResult]) {
    let mut files: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for result in results.iter() {
        files
            .entry(result.label.clone())
            .or_default()
            .push(result.file.clone());
    }
    for result in results.iter_mut() {
        let others: Vec<&String> = files
            .get(&result.label)
            .into_iter()
            .flatten()
            .filter(|file| **file != result.file)
            .collect();
        if others.is_empty() {
            continue;
        }
        let detail = others.iter().map(|file| format!("id also used by {file}"));
        match &mut result.outcome {
            Outcome::Fail(details) => details.extend(detail),
            outcome => *outcome = Outcome::Fail(detail.collect()),
        }
    }
}
