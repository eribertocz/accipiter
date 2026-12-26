"""Open one issue for each finding of a scheduled check that failed (CIN-2).

Usage: open_findings.py read <file>
       open_findings.py open <check>

`read` runs in the job of the check, which may write nothing in GitHub, and prints the findings as
its output `findings`. `open` runs in a job that may write issues and runs no code of the check:
it takes them from the environment variable `FINDINGS`. The file is what the check left behind:

- the report of `load`, a JSON object whose `findings` hold a `finding`, always in the same words,
  and the `detail` of the run (TST-2.10a);
- the log of `chaos`, the output of `cargo test`, where each test that failed is a finding
  (TST-2.11).

A check that failed without saying what it found, or left no file, did not reach its end: that is
the finding. Each issue is labelled `spec` and `spec-defect` for the specification author
(FLU-4.1). No second issue is opened for a finding that has an open one: they are told apart by
their title. An issue holds no output of the check, only the finding, its detail and the address
of the run.
"""
import json
import os
import pathlib
import re
import sys

import github_api

LABELS = ("spec", "spec-defect")
FAILED_TEST = re.compile(r"^test (?P<name>\S+)(?: - should panic)? \.\.\. FAILED$", re.MULTILINE)
UNFINISHED = {
    "finding": "it did not reach its end",
    "detail": "The check failed without a finding: the log of the run says why.",
}
ISSUES_OF_A_PAGE = 100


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


def title_of(check, finding):
    """Return the title that tells the finding of the check from any other."""
    return f"spec-defect: the scheduled check `{check}` found: {finding['finding']}"


def body_of(check, finding, run):
    """Return the text of the issue."""
    return (
        f"The scheduled check `{check}` (CIN-2) found something that a rule forbids.\n\n"
        f"**Finding:** {finding['finding']}\n\n**Detail:** {finding['detail']}\n\n"
        f"**Run:** {run}\n"
    )


def open_titles(fetch_json=github_api.fetch_json):
    """Return the titles of the open issues with both labels."""
    titles, page = set(), 1
    while True:
        issues = fetch_json(
            f"issues?state=open&labels={','.join(LABELS)}"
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
    already = open_titles(fetch_json)
    for finding in findings:
        title = title_of(check, finding)
        if title in already:
            print(f"already open: {title}")
            continue
        create_issue(title, body_of(check, finding, run_address()), LABELS)
        already.add(title)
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
