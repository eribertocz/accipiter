"""Decide which code checks of one workflow run take place (CIN-1.5, CIN-1.6).

The first job of each workflow that has code checks, `changes`, runs this program. It writes one
output per code check to the step outputs (`GITHUB_OUTPUT`), `<check>=true` or `<check>=false`,
and every code check has an `if:` on its own output, so a skipped check still reports a result.

On a pull request, the checks that run are found from its changed files:

- a file outside the specification scope (`.github/specification-scope.txt`, FLU-5.6), or one
  covered by an entry of `.github/code-reads-spec.txt` (CIN-1.6) that names no check, runs every
  code check;
- a file covered by entries that name checks runs those checks;
- any other file of the specification scope runs no code check.

A pull request that changes nothing runs every code check. Whatever it changes, a pull request
never runs `platforms`: the platforms run on every push to `main` and in the release workflow
(CIN-1.7). Any other event, such as a push to `main` or a schedule, runs every check.
"""
import os
import sys
from typing import NamedTuple

import pull_request

CODE_READS_FILE = pull_request.REPOSITORY_ROOT / ".github" / "code-reads-spec.txt"
PULL_REQUEST_EVENT = "pull_request"
OUTPUT_VARIABLE = "GITHUB_OUTPUT"
# The code checks of CIN-1.5, and the checks against the real servers of TST-3, which build and
# test code the same way. A check of this list that no workflow runs yet still gets an output.
CODE_CHECKS = (
    "format",
    "lint",
    "unsafe",
    "size",
    "test",
    "coverage",
    "dependencies",
    "dependency-graph",
    "boundaries",
    "conformance",
    "security",
    "fidelity",
    "parity",
    "mcp-conformance",
    "platforms",
    "openapi",
    "error-registry",
    "benchmarks",
    "identity-providers",
    "object-storage",
)
# The checks that a pull request never runs (CIN-1.7).
PUSH_ONLY_CHECKS = ("platforms",)


class CodeRead(NamedTuple):
    """One entry of `.github/code-reads-spec.txt` and the checks that read it.

    An empty `checks` means that every check reads the entry.
    """

    entry: str
    checks: tuple


def parse_code_reads(text):
    """Return the entries of the list: an entry, then optional check names, per line."""
    reads = []
    for line in pull_request.parse_scope(text):
        entry, *checks = line.split()
        reads.append(CodeRead(entry, tuple(checks)))
    return tuple(reads)


def read_code_reads(path=CODE_READS_FILE):
    """Return the entries of `.github/code-reads-spec.txt`."""
    return parse_code_reads(path.read_text(encoding="utf-8"))


def entries(code_reads):
    """Return the paths of the entries, without their check names."""
    return tuple(read.entry for read in code_reads)


def unknown_checks(code_reads):
    """Return one CIN-1.6 message per check name of the list that is not a code check."""
    return [
        f"CIN-1.6: {read.entry} names '{check}', which is not a code check of CIN-1.5"
        for read in code_reads
        for check in read.checks
        if check not in CODE_CHECKS
    ]


def checks_of_path(path, scope, code_reads):
    """Return the code checks that one changed path needs."""
    if not pull_request.covered(path, scope):
        return set(CODE_CHECKS)
    needed = set()
    for read in code_reads:
        if pull_request.covered(path, (read.entry,)):
            needed.update(read.checks or CODE_CHECKS)
    return needed


def checks_to_run(event_name, changed, scope, code_reads):
    """Return the code checks that run for one event and the paths its pull request changes."""
    if event_name != PULL_REQUEST_EVENT:
        return frozenset(CODE_CHECKS)
    needed = set(CODE_CHECKS) if not changed else set()
    for path in changed:
        needed.update(checks_of_path(path, scope, code_reads))
    return frozenset(needed.difference(PUSH_ONLY_CHECKS))


def decide(event_name):
    """Return the code checks that run for the event of this workflow run."""
    if event_name != PULL_REQUEST_EVENT:
        return frozenset(CODE_CHECKS)
    base, head = pull_request.event_range(pull_request.load_event())
    return checks_to_run(
        event_name,
        pull_request.changed_paths(base, head),
        pull_request.read_scope(),
        read_code_reads(),
    )


def outputs(running):
    """Return the step outputs: one `<check>=true|false` line per code check, in order."""
    return "".join(
        f"{check}={'true' if check in running else 'false'}\n" for check in CODE_CHECKS
    )


def main():
    """Entry point for the `changes` job: print and write the decision."""
    running = decide(os.environ.get("GITHUB_EVENT_NAME", ""))
    if running == frozenset(CODE_CHECKS):
        print("CIN-1.5: every code check runs")
    elif running == frozenset(CODE_CHECKS).difference(PUSH_ONLY_CHECKS):
        print("CIN-1.5, CIN-1.7: every code check but the platforms runs")
    elif running:
        named = ", ".join(check for check in CODE_CHECKS if check in running)
        print(f"CIN-1.6: only the code checks that read the changed files run: {named}")
    else:
        print("CIN-1.5: only specification files that no code reads changed; code checks skipped")
    with open(os.environ[OUTPUT_VARIABLE], "a", encoding="utf-8") as output:
        output.write(outputs(running))
    return 0


if __name__ == "__main__":
    sys.exit(main())
