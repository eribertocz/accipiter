"""Decide whether the code checks of one workflow run take place (CIN-1.5, CIN-1.6).

The first job of each workflow that has code checks, `changes`, runs this program. It writes
`code=true` or `code=false` to the step outputs (`GITHUB_OUTPUT`), and every code check of
CIN-1.5 has a job-level `if:` on that output, so a skipped check still reports a result.

The code checks are skipped (`code=false`) only on a pull request whose changed files are all in
the specification scope (`.github/specification-scope.txt`, FLU-5.6) and none in the list of
specification files that code reads (`.github/code-reads-spec.txt`, CIN-1.6). Any other event,
such as a push to `main` or a schedule, runs every check, and so does a pull request that changes
nothing.
"""
import os
import sys

import pull_request

CODE_READS_FILE = pull_request.REPOSITORY_ROOT / ".github" / "code-reads-spec.txt"
PULL_REQUEST_EVENT = "pull_request"
OUTPUT_VARIABLE = "GITHUB_OUTPUT"


def read_code_reads(path=CODE_READS_FILE):
    """Return the entries of `.github/code-reads-spec.txt`."""
    return pull_request.read_scope(path)


def code_checks_run(event_name, changed, scope, code_reads):
    """Whether the code checks run for one event and the paths its pull request changes."""
    if event_name != PULL_REQUEST_EVENT or not changed:
        return True
    specification_only = all(pull_request.covered(path, scope) for path in changed)
    read_by_code = any(pull_request.covered(path, code_reads) for path in changed)
    return read_by_code or not specification_only


def decide(event_name):
    """Return the decision for the event of this workflow run."""
    if event_name != PULL_REQUEST_EVENT:
        return True
    base, head = pull_request.event_range(pull_request.load_event())
    return code_checks_run(
        event_name,
        pull_request.changed_paths(base, head),
        pull_request.read_scope(),
        read_code_reads(),
    )


def main():
    """Entry point for the `changes` job: print and write the decision."""
    run = decide(os.environ.get("GITHUB_EVENT_NAME", ""))
    if run:
        print("CIN-1.5: the code checks run")
    else:
        print("CIN-1.5: only specification files that no code reads changed; code checks skipped")
    with open(os.environ[OUTPUT_VARIABLE], "a", encoding="utf-8") as output:
        output.write(f"code={'true' if run else 'false'}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
