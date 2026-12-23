"""Check `coverage`: the line coverage of each crate against its floor (CIN-1.11).

`cargo llvm-cov --json --summary-only` measures the line coverage of the workspace over
`cargo test --locked --all-targets` and writes, for every file it measured, the count of its lines
and of the lines covered. This check adds them up per crate, over the files of `crates/<crate>/src/`,
and compares each crate with its floor in `coverage-floors.toml`, `[floors]`, one whole
percentage per crate. A crate with no measured line counts as fully covered.

It fails, naming the crate, its coverage and its floor, when a crate is below its floor, and it
fails when a crate of the workspace has no floor, except the crates whose code runs only on
another platform or only in another job, which have none, or when a floor names no crate of the
workspace. The crates `accipiter-core`, `accipiter-identity`, `accipiter-receipt`,
`accipiter-audit`, `accipiter-session`, `accipiter-storage`, `accipiter-semantic` and
`accipiter-limits` have a floor of at least 75.

Usage: check_coverage.py <coverage.json> [--root <workspace root>].
"""
import json
import pathlib
import sys

import workspace

FLOORS_FILE = "coverage-floors.toml"
# Crates whose code runs only on another platform or only in another job (CIN-1.11).
WITHOUT_FLOOR = ("accipiter-windows-acl", "accipiter-conformance", "accipiter-benchmarks")
# The core crates and their least floor (CIN-1.11).
CORE_CRATES = (
    "accipiter-core",
    "accipiter-identity",
    "accipiter-receipt",
    "accipiter-audit",
    "accipiter-session",
    "accipiter-storage",
    "accipiter-semantic",
    "accipiter-limits",
)
CORE_FLOOR = 75
USAGE = "usage: check_coverage.py <coverage.json> [--root <workspace root>]"


def crate_lines(report, root, crates):
    """Return the lines and the covered lines of each crate, from the files of its `src/`."""
    sources = {crate.name: (crate.directory / "src").resolve() for crate in crates}
    lines = {name: [0, 0] for name in sources}
    for data in report.get("data", []):
        for measured in data.get("files", []):
            path = pathlib.Path(measured["filename"])
            path = (path if path.is_absolute() else root / path).resolve()
            summary = measured["summary"]["lines"]
            for name, source in sources.items():
                if path.is_relative_to(source):
                    lines[name][0] += summary["count"]
                    lines[name][1] += summary["covered"]
                    break
    return lines


def percentage(count, covered):
    """Return the line coverage in percent; a crate with no line counts as fully covered."""
    return 100.0 if count == 0 else 100.0 * covered / count


def floor_problems(floors, names):
    """Return the floors that are missing, not whole percentages, below the core floor, or
    for no crate of the workspace."""
    problems = []
    for name in sorted(names):
        if name not in WITHOUT_FLOOR and name not in floors:
            problems.append(f"CIN-1.11: {name} has no floor in {FLOORS_FILE}")
    for name, floor in sorted(floors.items()):
        if name not in names or name in WITHOUT_FLOOR:
            problems.append(f"CIN-1.11: {FLOORS_FILE} has a floor for {name}, which takes none")
        elif not isinstance(floor, int) or isinstance(floor, bool) or not 0 <= floor <= 100:
            problems.append(f"CIN-1.11: the floor of {name} is not a whole percentage")
        elif name in CORE_CRATES and floor < CORE_FLOOR:
            problems.append(f"CIN-1.11: the floor of {name} is {floor}, below {CORE_FLOOR}")
    return problems


def violations(report, root):
    """Return one message per crate below its floor and per problem of the floors."""
    _, crates = workspace.load(root)
    floors = workspace.read_toml(root / FLOORS_FILE).get("floors", {})
    names = {crate.name for crate in crates}
    messages = floor_problems(floors, names)
    for name, (count, covered) in sorted(crate_lines(report, root, crates).items()):
        floor = floors.get(name)
        if not isinstance(floor, int) or name in WITHOUT_FLOOR:
            continue
        measured = percentage(count, covered)
        if measured < floor:
            messages.append(
                f"CIN-1.11: {name} covers {measured:.2f}% of its lines, below its floor {floor}"
            )
    return messages


def main(arguments):
    """Entry point: print every violation and return 1 if there is any."""
    if not arguments:
        print(USAGE, file=sys.stderr)
        return 2
    report = json.loads(pathlib.Path(arguments[0]).read_text(encoding="utf-8"))
    found = violations(report, workspace.root_from_arguments(arguments[1:]))
    for message in found:
        print(message)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
