//! Running a case through each of its doors, and comparing them (CFS-3.8).

use std::path::{Path, PathBuf};

use super::steps::{Ran, Run, Seen};
use crate::case::{Case, Door};
use crate::failure::Failure;
use crate::run::Executor;

/// Runs the cases against the program that `scripts/ci/conformance_program.py` builds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveExecutor {
    program: PathBuf,
    fixtures: PathBuf,
    runs: PathBuf,
}

impl LiveExecutor {
    /// The executor of the repository at `root`.
    ///
    /// # Errors
    ///
    /// [`Failure`] when the program is not built.
    pub fn of(root: &Path) -> Result<Self, Failure> {
        let what = "find the program with the injected clock";
        let root = std::path::absolute(root).map_err(|error| Failure::new(what, error))?;
        let directory = root.join("target").join("conformance");
        let name = format!("accipiter{}", std::env::consts::EXE_SUFFIX);
        let program = directory.join("bin").join(name);
        if !program.is_file() {
            let reason = "run python3 scripts/ci/conformance_program.py";
            return Err(Failure::new(what, reason));
        }
        Ok(Self {
            program,
            fixtures: root.join("conformance").join("fixtures"),
            runs: directory.join("runs"),
        })
    }

    /// The same executor against another `program`, as the ordinary one of the same commit.
    #[must_use]
    pub fn against(mut self, program: PathBuf) -> Self {
        self.program = program;
        self
    }

    /// Runs `case` through `door`, in a directory that no other run has, so that two runners at once
    /// do not meet.
    fn through(&self, case: &Case, door: Door) -> Ran {
        let runner = std::process::id();
        let name = format!("{runner}-{}-{}", case.id, door.name());
        let root = self.runs.join(name);
        match Run::start(&self.program, &self.fixtures, root, case, door) {
            Ok(run) => run.finish(),
            Err(failure) => Ran {
                failures: vec![failure.to_string()],
                seen: Vec::new(),
            },
        }
    }
}

impl Executor for LiveExecutor {
    fn run(&self, case: &Case) -> Vec<String> {
        let mut failures = Vec::new();
        let mut first: Option<(Door, Vec<Seen>)> = None;
        for door in case.doors.listed() {
            let ran = self.through(case, door);
            let found = ran.failures.into_iter();
            failures.extend(found.map(|failure| format!("[{}] {failure}", door.name())));
            match &first {
                None => first = Some((door, ran.seen)),
                Some((other, seen)) => failures.extend(apart(*other, seen, door, &ran.seen)),
            }
        }
        failures
    }
}

/// Where the answers through two doors differ in their values, fingerprint or code.
fn apart(first: Door, left: &[Seen], second: Door, right: &[Seen]) -> Vec<String> {
    let mut found = Vec::new();
    for answer in left {
        let Some(other) = right.iter().find(|other| other.step == answer.step) else {
            continue;
        };
        let parts = [
            ("code", answer.status != other.status),
            ("values", answer.rows != other.rows),
            ("fingerprint", answer.fingerprint != other.fingerprint),
        ];
        for (part, _) in parts.into_iter().filter(|(_, differs)| *differs) {
            let (first, second) = (first.name(), second.name());
            let step = &answer.step;
            found.push(format!(
                "{step}: doors: {first} and {second} differ in the {part}"
            ));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// No difference.
    const NONE: [&str; 0] = [];

    #[test]
    fn cfs_3_8_the_doors_give_the_same_values_fingerprint_and_code() {
        let seen = |status: &str, rows, fingerprint| Seen {
            step: "ask".to_owned(),
            status: status.to_owned(),
            rows: Some(rows),
            fingerprint: Some(fingerprint),
        };
        let api = [seen("ok", json!([[1]]), json!("f"))];
        assert_eq!(apart(Door::Api, &api, Door::Mcp, &api), NONE);
        let mcp = [seen("CODE_X", json!([[2]]), json!("g"))];
        let found = [
            "ask: doors: api and mcp differ in the code",
            "ask: doors: api and mcp differ in the values",
            "ask: doors: api and mcp differ in the fingerprint",
        ];
        assert_eq!(apart(Door::Api, &api, Door::Mcp, &mcp), found);
    }
}
