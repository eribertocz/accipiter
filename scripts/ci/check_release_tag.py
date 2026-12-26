"""Verify a release tag before anything is built or published (CIN-4.2, CIN-4.3 step 1).

Usage: check_release_tag.py --tag <tag> --commit <sha> --run <workflow run id> [--wait]

The release fails, and nothing is published, unless:

- the tagged commit is on `main` (continuous-integration.md case 4);
- every check run on that commit concluded `success`, except the check runs of the release
  workflow run itself, which are still running. A job that `ci.yml` runs only in the release
  (`RELEASE_ONLY_JOBS`) may also be skipped: a push to `main` skips it by design. So may a job
  that a workflow runs only after a failure (`FAILURE_ONLY_JOBS`): a green run skips it, and the
  check run that failed stops the release by itself;
- the tag equals `v` plus the workspace version of `Cargo.toml` (case 5);
- `check_rule_coverage.py --release` passes (CFS-4.5).

The rehearsal (`delivery.yml`, CIN-4.9) runs the same check beside the other checks of a push to
`main`, with `--wait`: it waits, up to `WAIT_SECONDS`, while another check of the commit has not
finished, and stops at once when one failed. GitHub lists a job only once the jobs it needs have
ended, so the workflow runs of the commit are read too. The release never waits.

The facts about the commit come from the GitHub REST API, read with the automatic token
(`checks: read`, `contents: read`, `actions: read`). The token is never printed.
"""
import contextlib
import io
import sys
import time

import check_rule_coverage
import github_api
import workspace

MAIN_BRANCH = "main"
PER_PAGE = 100
# The jobs that `ci.yml` runs only in the release, by the name of their check run: their `if:`
# depends on `inputs.part`, so a push to `main` ends them as skipped.
RELEASE_ONLY_JOBS = ("compatibility-results",)
# The jobs that a workflow runs only after a failure, by the name of their check run: `load.yml` and
# `chaos.yml` report what they found, so a green run ends them as skipped.
FAILURE_ONLY_JOBS = ("report",)
SKIPPED_BY_DESIGN = RELEASE_ONLY_JOBS + FAILURE_ONLY_JOBS
WAIT_OPTION = "--wait"
WAIT_SECONDS = 120 * 60
POLL_SECONDS = 60
USAGE = "usage: check_release_tag.py --tag <tag> --commit <sha> --run <workflow run id> [--wait]"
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


def conclusion_of(run):
    """Return the conclusion of a check run or, while it has none, its status."""
    return run.get("conclusion") or run.get("status", "unknown")


def passed(run):
    """Return whether a check run is green, or skipped by design."""
    conclusion = conclusion_of(run)
    return conclusion == "success" or (
        conclusion == "skipped" and run.get("name") in SKIPPED_BY_DESIGN
    )


def counted_check_runs(check_runs, own_check_suite):
    """Return the check runs that do not belong to the suite of the running workflow."""
    return [run for run in check_runs if run.get("check_suite", {}).get("id") != own_check_suite]


def check_run_problems(commit, check_runs, own_check_suite):
    """Return one problem per check run of the commit that did not pass.

    The check runs of `own_check_suite`, the suite of the running workflow, are not counted. A
    commit with no other check run fails: its gates did not run.
    """
    counted = counted_check_runs(check_runs, own_check_suite)
    if not counted:
        return [f"CIN-4.3: commit {commit} has no check run"]
    return [
        f"CIN-4.3: check run '{run.get('name', '')}' on {commit} is {conclusion_of(run)}"
        for run in sorted(counted, key=lambda run: run.get("name", ""))
        if not passed(run)
    ]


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
            f"commits/{commit}/check-runs?per_page={PER_PAGE}&page={page}"
        )
        batch = document.get("check_runs", [])
        runs.extend(batch)
        if len(batch) < PER_PAGE or len(runs) >= document.get("total_count", 0):
            return runs
        page += 1


def fetch_facts(commit, run_id, fetch_json):
    """Read from the API whether `main` contains the commit, its check runs and our own suite."""
    return {
        "compare_status": fetch_json(f"compare/{commit}...{MAIN_BRANCH}").get("status"),
        "check_runs": fetch_check_runs(commit, fetch_json),
        "own_check_suite": fetch_json(f"actions/runs/{run_id}").get("check_suite_id"),
    }


def unfinished_runs(commit, run_id, fetch_json):
    """Return the name of every workflow run of the commit that has not completed.

    The runs of our own workflow are left out: one of them that waits for its turn would wait for
    this one, and this one for it.
    """
    own = fetch_json(f"actions/runs/{run_id}").get("workflow_id")
    document = fetch_json(f"actions/runs?head_sha={commit}&per_page={PER_PAGE}")
    return sorted(
        run.get("name") or ""
        for run in document.get("workflow_runs", [])
        if run.get("workflow_id") != own and run.get("status") != "completed"
    )


def settled(facts):
    """Return whether waiting can no longer change the answer: all ended, or one failed."""
    counted = counted_check_runs(facts["check_runs"], facts["own_check_suite"])
    ended = [run for run in counted if run.get("conclusion")]
    if any(not passed(run) for run in ended):
        return True
    return len(ended) == len(counted) and not facts["unfinished_runs"]


def wait_for_facts(commit, run_id, fetch_json, clock=time.monotonic, sleep=time.sleep):
    """Return the facts of the commit once they are settled, or as they are at the time limit."""
    last = clock() + WAIT_SECONDS
    while True:
        # Read before the check runs, so that a run seen as completed has all its check runs there.
        unfinished = unfinished_runs(commit, run_id, fetch_json)
        facts = {**fetch_facts(commit, run_id, fetch_json), "unfinished_runs": unfinished}
        if settled(facts) or clock() >= last:
            return facts
        sleep(POLL_SECONDS)


def unfinished_problems(commit, names):
    """Return one problem per workflow run that had not completed when the wait ended."""
    return [f"CIN-4.3: workflow run '{name}' on {commit} has not finished" for name in names]


def parse_arguments(arguments):
    """Return the tag, the commit, the run id and whether to wait, or None for a usage error."""
    wait = arguments[6:] == [WAIT_OPTION]
    if len(arguments) != (7 if wait else 6) or arguments[0:6:2] != ["--tag", "--commit", "--run"]:
        return None
    return arguments[1], arguments[3], arguments[5], wait


def main(arguments, fetch_json=github_api.fetch_json, root=workspace.REPOSITORY_ROOT):
    """Entry point: print one line and the problems; return 1 if the release must not go on."""
    parsed = parse_arguments(arguments)
    if parsed is None:
        print(USAGE, file=sys.stderr)
        return 2
    tag, commit, run_id, wait = parsed
    try:
        facts = (wait_for_facts if wait else fetch_facts)(commit, run_id, fetch_json)
    except github_api.ApiError as error:
        print(f"FAIL release-tag\n{error}")
        return 1
    found = problems(tag, commit, facts, root)
    found += unfinished_problems(commit, facts.get("unfinished_runs", []))
    print("FAIL release-tag" if found else "ok release-tag")
    for message in found:
        print(message)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
