"""Verify a release tag before anything is built or published (CIN-4.2, CIN-4.3 step 1).

Usage: check_release_tag.py --tag <tag> --commit <sha> --run <workflow run id>

The release fails, and nothing is published, unless:

- the tagged commit is on `main` (continuous-integration.md case 4);
- the push run of that commit is green: every check run on it concluded `success`, or `skipped`
  for a check that a push to `main` does not run (CIN-1.13), except the check runs of the release
  workflow run itself, which are still running; the release then runs every check on the commit
  (CIN-4.3);
- the tag equals `v` plus the workspace version of `Cargo.toml` (case 5);
- `check_rule_coverage.py --release` passes (CFS-4.5).

The facts about the commit come from the GitHub REST API, read with the automatic token
(`checks: read`, `contents: read`). The token is never printed.
"""
import contextlib
import io
import sys

import check_rule_coverage
import github_api
import workspace

MAIN_BRANCH = "main"
# The conclusions of a green push run: a check that a push to `main` does not run ends skipped
# (CIN-1.13).
GREEN = ("success", "skipped")
CHECK_RUNS_PER_PAGE = 100
USAGE = "usage: check_release_tag.py --tag <tag> --commit <sha> --run <workflow run id>"
# Status of `compare/<commit>...main` when `main` contains the commit.
CONTAINED_STATUSES = ("identical", "ahead")


def workspace_version(root):
    """Return the version of `[workspace.package]` in the root `Cargo.toml`."""
    manifest = workspace.read_toml(root / "Cargo.toml")
    return manifest.get("workspace", {}).get("package", {}).get("version", "")


def tag_problems(tag, version):
    """Return the problem of a tag that is not `v` plus the workspace version."""
    expected = f"v{version}"
    if tag != expected:
        return [f"CIN-4.3: tag {tag} does not match the workspace version {version} ({expected})"]
    return []


def branch_problems(commit, compare_status):
    """Return the problem of a commit that `main` does not contain."""
    if compare_status not in CONTAINED_STATUSES:
        return [f"CIN-4.3: commit {commit} is not on {MAIN_BRANCH}"]
    return []


def check_run_problems(commit, check_runs, own_check_suite):
    """Return one problem per check run of the commit that concluded neither `success` nor
    `skipped`.

    The check runs of `own_check_suite`, the suite of the running release workflow, are not
    counted. A commit with no other successful check run fails: its gates did not run.
    """
    counted = [run for run in check_runs if run.get("check_suite", {}).get("id") != own_check_suite]
    if not any(run.get("conclusion") == "success" for run in counted):
        return [f"CIN-4.3: commit {commit} has no check run"]
    problems = []
    for run in sorted(counted, key=lambda run: run.get("name", "")):
        conclusion = run.get("conclusion") or run.get("status", "unknown")
        if conclusion not in GREEN:
            problems.append(f"CIN-4.3: check run '{run.get('name', '')}' on {commit} is {conclusion}")
    return problems


def coverage_problems(root):
    """Return the problem of a release whose coverage scope is not closed (CFS-4.5)."""
    report = io.StringIO()
    with contextlib.redirect_stdout(report):
        code = check_rule_coverage.main(["--release", "--root", str(root)])
    if code != 0:
        detail = [line for line in report.getvalue().splitlines() if not line.startswith("FAIL")]
        return ["CFS-4.5: rule-coverage --release failed", *detail]
    return []


def problems(tag, commit, facts, root):
    """Return every problem of a release; `facts` holds what the API said about the commit."""
    return (
        tag_problems(tag, workspace_version(root))
        + branch_problems(commit, facts["compare_status"])
        + check_run_problems(commit, facts["check_runs"], facts["own_check_suite"])
        + coverage_problems(root)
    )


def fetch_check_runs(commit, fetch_json):
    """Return every check run of a commit, following the pages of the API."""
    runs, page = [], 1
    while True:
        document = fetch_json(
            f"commits/{commit}/check-runs?per_page={CHECK_RUNS_PER_PAGE}&page={page}"
        )
        batch = document.get("check_runs", [])
        runs.extend(batch)
        if len(batch) < CHECK_RUNS_PER_PAGE or len(runs) >= document.get("total_count", 0):
            return runs
        page += 1


def fetch_facts(commit, run_id, fetch_json):
    """Read from the API whether `main` contains the commit, its check runs and our own suite."""
    return {
        "compare_status": fetch_json(f"compare/{commit}...{MAIN_BRANCH}").get("status"),
        "check_runs": fetch_check_runs(commit, fetch_json),
        "own_check_suite": fetch_json(f"actions/runs/{run_id}").get("check_suite_id"),
    }


def parse_arguments(arguments):
    """Return the tag, the commit and the run id, or None for a usage error."""
    if len(arguments) != 6 or arguments[0::2] != ["--tag", "--commit", "--run"]:
        return None
    return arguments[1], arguments[3], arguments[5]


def main(arguments, fetch_json=github_api.fetch_json, root=workspace.REPOSITORY_ROOT):
    """Entry point: print one line and the problems; return 1 if the release must not go on."""
    parsed = parse_arguments(arguments)
    if parsed is None:
        print(USAGE, file=sys.stderr)
        return 2
    tag, commit, run_id = parsed
    try:
        facts = fetch_facts(commit, run_id, fetch_json)
    except github_api.ApiError as error:
        print(f"FAIL release-tag\n{error}")
        return 1
    found = problems(tag, commit, facts, root)
    print("FAIL release-tag" if found else "ok release-tag")
    for message in found:
        print(message)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
