//! The runner against the real program: an expectation that is wrong fails and names its step, and
//! the released program has no clock to change (CFS-3, CFS-3.11).
//!
//! These tests need the program that `scripts/ci/conformance_program.py` builds, so they are
//! ignored by the ordinary test run and `just conformance` runs them.

#![cfg(test)]

use std::fs;
use std::path::{Path, PathBuf};

use accipiter_conformance::discover::case_files;
use accipiter_conformance::live::executor::LiveExecutor;
use accipiter_conformance::live::time::FILE_VARIABLE;
use accipiter_conformance::run::{CaseResult, Outcome, run_suite};
use accipiter_conformance::specification::Specification;
use accipiter_conformance::validate::Context;

/// The root of this repository.
fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The result of the one case of `tests/fixtures/<name>`, run by `executor` with the fixtures of the
/// suite.
fn result_of(name: &str, executor: &LiveExecutor) -> CaseResult {
    let root = repository();
    let specification = Specification::load(&root).unwrap();
    let invented = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let context = Context {
        specification: &specification,
        fixtures: &root.join("conformance/fixtures"),
        golden: &invented.join("conformance/golden"),
    };
    let files = case_files(&invented).unwrap();
    assert_eq!(files.len(), 1, "{name}");
    let report = run_suite(&files, context, executor);
    report.results()[0].clone()
}

/// The runner of the suite.
fn suite() -> LiveExecutor {
    LiveExecutor::of(&repository()).unwrap()
}

/// What failed in the case of `tests/fixtures/<name>`, run by `executor`.
fn failures_of(name: &str, executor: &LiveExecutor) -> Vec<String> {
    match result_of(name, executor).outcome {
        Outcome::Fail(found) => found,
        other => panic!("{name}: {other:?}"),
    }
}

// Covers: CFS-3
#[test]
#[ignore = "needs the program with the injected clock"]
fn cfs_3_an_expectation_put_wrong_on_purpose_fails_and_names_its_step() {
    let found = failures_of("wrong", &suite());
    let expected = [
        "[api] wrong-status: status: ok instead of ACC_REC_REQUEST_MALFORMED",
        "[api] wrong-code: status: E_NAME_NOT_FOUND instead of ACC_REC_REQUEST_MALFORMED",
        "[api] wrong-rows: rows: row 2 of the file is not there",
        "[api] wrong-order: rows: row 1 of the file is not there",
        "[api] wrong-order: rows: row 3 of the file is not there",
        "[api] wrong-fingerprint: fingerprint: another than the expected one",
        "[api] wrong-document: document: $.manifest_id is unexpected",
        "[api] wrong-document: document: $.session_id is unexpected",
        "[api] wrong-document: document: $.ticket is unexpected",
        "[api] wrong-audit: audit: 2 records instead of 1",
        "[api] wrong-audit: audit: the purpose query instead of discover",
        "[api] wrong-audit: audit: the purpose query instead of discover",
        "[api] wrong-audit: audit: the outcome ok instead of error",
        "[api] wrong-absent: absent[0]: the answer holds it",
        "[api] wrong-identical: identical_to: another body than that of `wrong-rows`",
    ];
    for line in expected {
        assert!(found.contains(&line.to_owned()), "{line}\n{found:#?}");
    }
    assert!(
        !found.iter().any(|line| line.contains("right")),
        "{found:#?}"
    );
}

// Covers: CFS-3.2
#[test]
#[ignore = "needs the program with the injected clock"]
fn cfs_3_2_every_action_of_the_test_environment_is_done() {
    let found = failures_of("actions", &suite());
    // The one wrong step is the last: everything before it did what its action says.
    assert_eq!(
        found,
        ["[api] last: status: ok instead of ACC_REC_REQUEST_MALFORMED"]
    );
}

// Covers: CFS-3.11
#[test]
#[ignore = "needs the program with the injected clock, and the ordinary one"]
fn cfs_3_11_the_released_program_has_no_clock_to_change() {
    let root = repository();
    let suffix = std::env::consts::EXE_SUFFIX;
    let holds = |directory: &Path, name: &str| {
        let program = fs::read(directory.join(format!("{name}{suffix}"))).unwrap();
        let name = FILE_VARIABLE.as_bytes();
        program.windows(name.len()).any(|window| window == name)
    };
    let injected = root.join("target/conformance/bin");
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or(root.join("target"), PathBuf::from);
    let ordinary = target.join("debug");
    assert!(holds(&injected, "accipiter"));
    for program in ["accipiter", "accipiter-worker"] {
        assert!(!holds(&ordinary, program), "{program}");
    }
    // The case is of 2001: only a program whose clock is of then takes its token.
    assert_eq!(result_of("clock", &suite()).outcome, Outcome::Pass);
    let released = suite().against(ordinary.join(format!("accipiter{suffix}")));
    let refused = ["[api] ask: status: ACC_IDN_TOKEN_INVALID instead of ok"];
    assert_eq!(failures_of("clock", &released), refused);
}
