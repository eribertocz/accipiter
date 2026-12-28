"""Open one issue for each finding of a scheduled check that failed (CIN-2).

Usage: open_findings.py read <file>
       open_findings.py open <check>

`read` runs in the job of the check, which may write nothing in GitHub, and prints the findings as
its output `findings`. `open` runs in a job that may write issues and runs no code of the check:
it takes them from the environment variable `FINDINGS`. The file is what the check left behind:

- the report of `load`, a JSON object whose `findings` hold a `finding`, always in the same words,
  and the `detail` of the run (TST-2.10a);
- the log of `chaos`, the output of `cargo test`, where each test that failed is a finding
  (TST-2.11);
- the report of `advisories`, `fuzz`, `mutants` or `upstream-watch`, an object like that of `load`,
  which `advisories.py`, `fuzz.py`, `mutants.py` or `upstream_watch.py` writes.

A check that failed without saying what it found, or left no file, did not reach its end: that is
the finding. Each issue is labelled `spec` and `spec-defect` for the specification author
(FLU-4.1), and that of a new tag of a neighbor `spec` and `cross-module` (CIN-2.5). No second issue
is opened for a finding that has an open one: they are told apart by their title. An issue holds no
output of the check, only the finding, its detail and the address of the run.
"""
import json
import os
import pathlib
import re
import sys
import time

import github_api

LABELS = ("spec", "spec-defect")
UPSTREAM_WATCH = "upstream-watch"
UPSTREAM_LABELS = ("spec", "cross-module")
# GitHub asks for a second between two writes, and refuses a program that sends many at once.
SECONDS_BETWEEN_ISSUES = 1
FAILED_TEST = re.compile(r"^test (?P<name>\S+)(?: - should panic)? \.\.\. FAILED$", re.MULTILINE)
UNFINISHED = {
    "finding": "it did not reach its end",
    "detail": "The check failed without a finding: the log of the run says why.",
}
ISSUES_OF_A_PAGE = 100
# The longest title that GitHub takes.
LONGEST_TITLE = 256


def findings_of(text):
    """Return the findings in what a check left behind, or the one that it did not end."""
    try:
        found = json.loads(text)["findings"]
    except (ValueError, KeyError, TypeError):
        names = sorted(set(FAILED_TEST.findall(text)))
        found = [{"finding": name, "detail": "The test failed."} for name in names]
    return found or [UNFINISHED]


def told_findings(text):
    """Return the findings that `read` printed, or the one that the check did not end."""
    return json.loads(text) if text else [UNFINISHED]


def labels_of(check, finding):
    """Return the labels of the issue: a new tag is no defect, but a watch that fails is one."""
    is_tag = check == UPSTREAM_WATCH and finding["finding"] != UNFINISHED["finding"]
    return UPSTREAM_LABELS if is_tag else LABELS


def title_of(check, finding):
    """Return the title that tells the finding of the check from any other."""
    if labels_of(check, finding) == UPSTREAM_LABELS:
        return f"[cross-module] {finding['finding']} is published"
    title = f"spec-defect: the scheduled check `{check}` found: {finding['finding']}"
    return title[:LONGEST_TITLE]


def body_of(check, finding, run):
    """Return the text of the issue."""
    if labels_of(check, finding) == UPSTREAM_LABELS:
        return (
            f"{finding['finding']} is published, and no issue named it: {finding['detail']}\n\n"
            "Its release notes and its roadmap are to be read (RDM-5.5).\n\n"
            f"**Run of `{check}` (CIN-2.5):** {run}\n"
        )
    return (
        f"The scheduled check `{check}` (CIN-2) found something that a rule forbids.\n\n"
        f"**Finding:** {finding['finding']}\n\n**Detail:** {finding['detail']}\n\n"
        f"**Run:** {run}\n"
    )


def open_titles(fetch_json=github_api.fetch_json, labels=LABELS):
    """Return the titles of the open issues with all of `labels`."""
    titles, page = set(), 1
    while True:
        issues = fetch_json(
            f"issues?state=open&labels={','.join(labels)}"
            f"&per_page={ISSUES_OF_A_PAGE}&page={page}"
        )
        titles.update(issue["title"] for issue in issues)
        if len(issues) < ISSUES_OF_A_PAGE:
            return titles
        page += 1


def run_address():
    """Return the address of the run, from the variables that GitHub Actions sets."""
    server = os.environ.get("GITHUB_SERVER_URL", "https://github.com")
    repository = os.environ.get("GITHUB_REPOSITORY", "")
    return f"{server}/{repository}/actions/runs/{os.environ.get('GITHUB_RUN_ID', '')}"


def open_issues(check, findings, fetch_json, create_issue):
    """Open an issue for each finding that has none open."""
    already = set()
    for labels in sorted({labels_of(check, finding) for finding in findings}):
        already |= open_titles(fetch_json, labels)
    for finding in findings:
        title = title_of(check, finding)
        if title in already:
            print(f"already open: {title}")
            continue
        create_issue(title, body_of(check, finding, run_address()),
                     labels_of(check, finding))
        already.add(title)
        time.sleep(SECONDS_BETWEEN_ISSUES)
        print(f"opened: {title}")


def main(arguments, fetch_json=github_api.fetch_json, create_issue=github_api.create_issue):
    """Read the findings, or open the issues that are missing, and return the exit code."""
    if len(arguments) != 2 or arguments[0] not in ("read", "open"):
        print("usage: open_findings.py read <file> | open <check>")
        return 2
    command, argument = arguments
    if command == "read":
        file = pathlib.Path(argument)
        text = file.read_text(encoding="utf-8") if file.is_file() else ""
        print(f"findings={json.dumps(findings_of(text))}")
        return 0
    try:
        findings = told_findings(os.environ.get("FINDINGS", ""))
        open_issues(argument, findings, fetch_json, create_issue)
    except github_api.ApiError as error:
        print(f"FAIL open-findings\n{error}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
