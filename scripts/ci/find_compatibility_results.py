"""Find the CI results a release builds its compatibility matrix from (CIN-5.1, CIN-5.4).

Usage: find_compatibility_results.py --commit <sha> [--github-output <file>]

The results of a commit are the artifact `compatibility-results` of the latest `ci` workflow run
that a push of that commit started, whatever its conclusion: the builder judges the checks. With
`--github-output`, the id of that run is appended to the file as `run=<id>`, so that the next step
downloads the artifact. If there is no such run, or the run has no unexpired artifact of that name,
the script fails, so the release attaches nothing (CIN-5.4, CIN-4.4).

The runs and artifacts come from the GitHub REST API, read with the automatic token
(`actions: read`).
"""
import sys

import github_api

WORKFLOW = "ci.yml"
ARTIFACT = "compatibility-results"
PER_PAGE = 100
USAGE = "usage: find_compatibility_results.py --commit <sha> [--github-output <file>]"


class NotFound(Exception):
    """No run or no artifact holds the results of the commit."""


def latest_run(commit, fetch_json):
    """Return the id of the latest `ci` push run of the commit."""
    document = fetch_json(
        f"actions/workflows/{WORKFLOW}/runs?event=push&head_sha={commit}&per_page={PER_PAGE}"
    )
    runs = [run for run in document.get("workflow_runs", []) if run.get("head_sha") == commit]
    if not runs:
        raise NotFound(f"CIN-5.4: no ci push run on commit {commit}")
    return max(run["id"] for run in runs)


def check_artifact(commit, run_id, fetch_json):
    """Fail unless the run has an unexpired artifact `compatibility-results`."""
    document = fetch_json(f"actions/runs/{run_id}/artifacts?name={ARTIFACT}&per_page={PER_PAGE}")
    present = [
        artifact
        for artifact in document.get("artifacts", [])
        if artifact.get("name") == ARTIFACT and not artifact.get("expired", False)
    ]
    if not present:
        raise NotFound(f"CIN-5.4: ci run {run_id} of commit {commit} has no artifact {ARTIFACT}")


def parse_arguments(arguments):
    """Return the commit and the output file (or None), or None for a usage error."""
    if len(arguments) == 2 and arguments[0] == "--commit":
        return arguments[1], None
    if len(arguments) == 4 and arguments[0::2] == ["--commit", "--github-output"]:
        return arguments[1], arguments[3]
    return None


def main(arguments, fetch_json=github_api.fetch_json):
    """Entry point: print one line and the problem; return 1 if there are no results."""
    parsed = parse_arguments(arguments)
    if parsed is None:
        print(USAGE, file=sys.stderr)
        return 2
    commit, output = parsed
    try:
        run_id = latest_run(commit, fetch_json)
        check_artifact(commit, run_id, fetch_json)
    except (github_api.ApiError, NotFound) as error:
        print(f"FAIL compatibility-results\n{error}")
        return 1
    if output is not None:
        with open(output, "a", encoding="utf-8") as file:
            file.write(f"run={run_id}\n")
    print("ok compatibility-results")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
