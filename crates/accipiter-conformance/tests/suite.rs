//! The runner against invented suites (CFS-2 to CFS-6). The suites are under `tests/fixtures`.

#![cfg(test)]

use std::path::{Path, PathBuf};

use accipiter_conformance::discover::{CaseFile, case_files};
use accipiter_conformance::run::{CaseResult, Outcome, Report, run_suite};
use accipiter_conformance::specification::Specification;
use accipiter_conformance::validate::Context;
use accipiter_conformance::version::Version;

fn root(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn specification(name: &str) -> Specification {
    let version = Version::parse("0.1.0").expect("a version");
    Specification::load_with_version(&root(name), version).expect("the invented specification")
}

fn report_of(name: &str, files: &[CaseFile]) -> Report {
    let specification = specification(name);
    let fixtures = root(name).join("conformance").join("fixtures");
    let context = Context {
        specification: &specification,
        fixtures: &fixtures,
    };
    run_suite(files, context)
}

fn suite() -> Report {
    report_of(
        "suite",
        &case_files(&root("suite")).expect("the case files"),
    )
}

fn result(report: &Report, label: &str) -> CaseResult {
    report
        .results()
        .iter()
        .find(|result| result.label == label)
        .cloned()
        .unwrap_or_else(|| panic!("no result for {label}"))
}

/// The detail lines of a failed case, or a panic if it did not fail.
fn details(label: &str) -> Vec<String> {
    match result(&suite(), label).outcome {
        Outcome::Fail(details) => details,
        outcome => panic!("{label} did not fail: {outcome:?}"),
    }
}

fn fails_with(label: &str, expected: &str) {
    let details = details(label);
    assert!(
        details.iter().any(|detail| detail == expected),
        "{label}: {details:?}"
    );
}

#[test]
fn cfs_1_1_every_toml_case_file_is_read_and_other_files_are_not() {
    let files = case_files(&root("suite")).expect("the case files");
    let names: Vec<&str> = files.iter().map(|file| file.name.as_str()).collect();
    assert!(names.contains(&"conformance/attacks/idn-attack-001.toml"));
    assert!(names.contains(&"conformance/parity/ses-parity-001.toml"));
    assert!(names.contains(&"conformance/cases/contract/contract-later-001.toml"));
    assert!(!names.iter().any(|name| {
        std::path::Path::new(name)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("csv"))
    }));
    assert_eq!(files.len(), 16);
}

#[test]
fn cfs_1_1_a_file_that_is_not_toml_fails() {
    let details = details("conformance/cases/ses/ses-not-toml-001.toml");
    assert_eq!(details.len(), 1);
    assert!(details[0].starts_with("file: not TOML"), "{details:?}");
}

#[test]
fn cfs_2_1_id_differs_from_file_name_fails() {
    fails_with(
        "ses-other-name-001",
        "id: `ses-other-name-001` differs from the file name `ses-wrong-name`",
    );
}

#[test]
fn cfs_2_1_area_differs_from_rule_prefix_fails() {
    fails_with(
        "idn-wrong-area-001",
        "rules: area `idn` differs from `ses`, the area of SES-1.3",
    );
}

#[test]
fn cfs_2_1_area_of_con_is_contract() {
    assert_eq!(
        result(&suite(), "contract-later-001").outcome,
        Outcome::Pending
    );
}

#[test]
fn cfs_3_1_empty_rules_fail() {
    fails_with("ses-no-rules-001", "rules: lists no rule");
}

#[test]
fn cfs_4_1_rule_that_does_not_exist_fails() {
    fails_with(
        "ses-unknown-rule-001",
        "rules: `SES-99.1` is not a rule of spec/INDEX.md",
    );
}

#[test]
fn cfs_3_2_action_outside_the_list_fails() {
    fails_with(
        "ses-unknown-action-001",
        "steps[0].do: `reboot_machine` is not an environment action of CFS-3.2",
    );
}

#[test]
fn cfs_3_2_step_with_both_call_and_do_fails() {
    fails_with("ses-call-and-do-001", "steps[0]: has both call and do");
    fails_with("ses-call-and-do-001", "steps[1]: has neither call nor do");
}

#[test]
fn cfs_3_3_status_outside_the_registry_fails() {
    fails_with(
        "ses-bad-status-001",
        "steps[0].expect.status: `NOT_A_REGISTRY_CODE` is neither ok nor a code of the registry",
    );
}

#[test]
fn cfs_3_3_registry_code_and_ok_pass_validation() {
    let report = suite();
    assert_eq!(result(&report, "ses-later-001").outcome, Outcome::Pending);
    assert_eq!(result(&report, "idn-attack-001").outcome, Outcome::Pending);
}

#[test]
fn cfs_3_8_doors_outside_the_list_fail() {
    fails_with(
        "ses-bad-since-clock-001",
        "doors: neither \"all\" nor a list from api, mcp and sql",
    );
}

#[test]
fn cfs_3_11_since_and_clock_are_checked() {
    fails_with(
        "ses-bad-since-clock-001",
        "since: `0.1` is not a version x.y.z",
    );
    fails_with(
        "ses-bad-since-clock-001",
        "clock: `2026-03-01T12:00:00+01:00` is not an RFC 3339 UTC instant",
    );
}

#[test]
fn cfs_2_fixtures_that_do_not_exist_fail() {
    fails_with(
        "ses-missing-fixtures-001",
        "config: no fixture conformance/fixtures/configs/absent.toml",
    );
    fails_with(
        "ses-missing-fixtures-001",
        "model: no fixture conformance/fixtures/models/absent",
    );
    fails_with(
        "ses-missing-fixtures-001",
        "data: no fixture conformance/fixtures/data/../data",
    );
}

#[test]
fn cfs_4_4_case_with_later_since_is_pending() {
    let report = suite();
    for label in ["ses-later-001", "ses-parity-001", "contract-later-001"] {
        assert_eq!(result(&report, label).outcome, Outcome::Pending, "{label}");
    }
}

#[test]
fn cfs_4_4_due_case_with_a_call_fails() {
    assert_eq!(
        details("ses-due-001"),
        ["call not available in this version: `open_session`"]
    );
    assert_eq!(
        details("ses-action-only-001"),
        ["environment action not available in this version"]
    );
}

#[test]
fn cfs_3_10_order_of_the_cases_changes_nothing() {
    let mut files = case_files(&root("suite")).expect("the case files");
    let forward = report_of("suite", &files).text();
    files.reverse();
    let backward = report_of("suite", &files).text();
    files.rotate_left(5);
    let rotated = report_of("suite", &files).text();
    assert_eq!(forward, backward);
    assert_eq!(forward, rotated);
}

#[test]
fn cfs_6_2_one_case_can_be_selected() {
    let report = suite();
    let only = report.only("ses-later-001").expect("the case");
    assert_eq!(only.results().len(), 1);
    assert_eq!(
        only.text(),
        "pending ses-later-001 (SES-1.3)\n1 cases: 0 pass, 0 fail, 1 pending\n"
    );
    assert!(report.only("no-such-case").is_none());
}

#[test]
fn cfs_6_3_report_lists_every_case_with_outcome_and_rules() {
    let text = suite().text();
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines.contains(&"pending ses-later-001 (SES-1.3)"));
    assert!(lines.contains(&"fail ses-due-001 (SES-1.3, SES-6.5)"));
    assert!(lines.contains(
        &"  conformance/cases/ses/ses-due-001.toml: call not available in this version: `open_session`"
    ));
    assert_eq!(lines.last(), Some(&"16 cases: 0 pass, 12 fail, 4 pending"));
    let pending_detail = lines
        .windows(2)
        .any(|pair| pair[0].starts_with("pending") && pair[1].starts_with("  "));
    assert!(!pending_detail, "only failures print detail");
}

#[test]
fn cfs_6_3_two_cases_with_one_id_both_fail() {
    let files = case_files(&root("duplicates")).expect("the case files");
    let report = report_of("duplicates", &files);
    let outcomes: Vec<&Outcome> = report
        .results()
        .iter()
        .map(|result| &result.outcome)
        .collect();
    assert_eq!(
        outcomes,
        [
            &Outcome::Fail(vec![
                "id also used by conformance/parity/ses-twice-001.toml".to_owned()
            ]),
            &Outcome::Fail(vec![
                "id also used by conformance/cases/ses/ses-twice-001.toml".to_owned()
            ]),
        ]
    );
}
