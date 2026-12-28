"""Measure how well the tests of the core crates notice a change of the code (CIN-2.6).

Usage: mutants.py run <crate>
       mutants.py report

`run` changes the crate in one place at a time with `cargo-mutants` and runs its tests. It changes
the files where they are, because the tests read files that git ignores (`target/upstream/`,
`extensions/`), so it refuses to start when `crates/` has a change that is not committed. It writes
`target/mutants/<crate>.json`. `report` joins those files in `target/mutants/report.json`: the
mutation score of each crate, which is the share of the changes that some test noticed, among those
that compile, and each change that none did.

Nothing here blocks a pull request. A finding, in the form that `open_findings.py` reads, is a
crate where a change of a function that a rule names went unnoticed: the documentation of the
function cites the identifier of the rule. A crate has one finding, however many functions it is
about, always in the same words. A crate that was not measured is a finding too.
"""
import json
import re
import shutil
import subprocess
import sys

import workspace

OUTPUT = workspace.REPOSITORY_ROOT / "target" / "mutants"
# The crates that CIN-1.11 names, whose floor is at least 75.
CRATES = (
    "accipiter-core",
    "accipiter-identity",
    "accipiter-receipt",
    "accipiter-audit",
    "accipiter-session",
    "accipiter-storage",
    "accipiter-semantic",
    "accipiter-limits",
)
# What the tests of a crate use and its manifest leaves to the other crates of the workspace, which
# are not built here.
FEATURES = {"accipiter-audit": ("--features", "tokio/macros")}
# `cargo-mutants` ends with 2 when a change went unnoticed and with 3 when one hung the tests.
MEASURED = (0, 2, 3)
NOTICED, HUNG, UNNOTICED = "CaughtMutant", "Timeout", "MissedMutant"
# How many functions a finding lists: the findings travel in one environment variable.
MOST_LISTED = 20
RULE = re.compile(r"\b[A-Z]{3}-\d+\.\d+")
ABOVE_A_FUNCTION = ("//", "#[", ")]")


def documentation(lines, line):
    """Return the comments and attributes right above the 1-based `line` of a file."""
    above = []
    for text in reversed(lines[:line - 1]):
        if not text.strip().startswith(ABOVE_A_FUNCTION):
            break
        above.append(text)
    return "\n".join(above)


def survivor_of(mutant, root):
    """Return what is kept of a change that no test noticed."""
    function = mutant.get("function")
    lines = (root / mutant["file"]).read_text(encoding="utf-8").splitlines()
    start = function["span"]["start"]["line"] if function else 1
    return {
        "file": mutant["file"],
        "line": mutant["span"]["start"]["line"],
        "function": function["function_name"] if function else None,
        "change": mutant["name"].split(": ", 1)[-1],
        "named_by_a_rule": bool(function and RULE.search(documentation(lines, start))),
    }


def summary_of(crate, outcomes, root=workspace.REPOSITORY_ROOT):
    """Return the score of a crate and its survivors, from the outcomes of `cargo-mutants`."""
    tested = [outcome for outcome in outcomes["outcomes"] if outcome["scenario"] != "Baseline"]
    counts = {name: sum(outcome["summary"] == name for outcome in tested)
              for name in (NOTICED, HUNG, UNNOTICED)}
    noticed, compiled = counts[NOTICED] + counts[HUNG], sum(counts.values())
    return {
        "crate": crate,
        "changes": compiled,
        "noticed": noticed,
        "score": round(100 * noticed / compiled, 1) if compiled else None,
        "survivors": [survivor_of(outcome["scenario"]["Mutant"], root)
                      for outcome in tested if outcome["summary"] == UNNOTICED],
    }


def run_crate(crate, run=subprocess.run, output=OUTPUT):
    """Measure one crate and write its summary; return the exit code."""
    root = workspace.REPOSITORY_ROOT
    changed = run(["git", "status", "--porcelain", "crates"], cwd=root, check=True,
                  stdout=subprocess.PIPE, text=True).stdout
    if changed:
        print(f"FAIL mutants {crate}\ncommit the changes of crates/ first:\n{changed.rstrip()}")
        return 1
    summary, work = output / f"{crate}.json", output / "work" / crate
    summary.unlink(missing_ok=True)
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    completed = run(
        ["cargo", "mutants", "--in-place", "--package", crate, "--output", str(work),
         "--colors", "never", "--cargo-arg=--locked", *FEATURES.get(crate, ())],
        cwd=root, check=False, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
    )
    if completed.returncode not in MEASURED:
        print(f"FAIL mutants {crate}\n{completed.stdout.rstrip()}")
        return 1
    outcomes = json.loads((work / "mutants.out" / "outcomes.json").read_text(encoding="utf-8"))
    summary.write_text(json.dumps(summary_of(crate, outcomes), indent=1), encoding="utf-8")
    print(f"ok mutants {crate}")
    return 0


def unnoticed_of(summary):
    """Return one text for each function that a rule names and where a change went unnoticed."""
    lines = {}
    for survivor in summary["survivors"]:
        if survivor["named_by_a_rule"]:
            place = (survivor["file"], survivor["function"])
            lines.setdefault(place, set()).add(survivor["line"])
    return [f"`{function}` in `{file}`, line {', '.join(map(str, sorted(found)))}"
            for (file, function), found in sorted(lines.items())]


def detail_of(functions):
    """Return the detail of a finding: the first functions, and how many more there are."""
    detail = "The functions, with the lines of the changes: " + "; ".join(functions[:MOST_LISTED])
    remaining = len(functions) - MOST_LISTED
    more = f"; and {remaining} more" if remaining > 0 else ""
    return f"{detail}{more}. The artifact `mutation-scores` of the run holds every change."


def findings_of(summaries):
    """Return the findings of `{crate: summary}`, at most one for each crate."""
    findings = []
    for crate in CRATES:
        if crate not in summaries:
            findings.append({"finding": f"`{crate}` was not measured",
                             "detail": "The log of its job says why."})
            continue
        functions = unnoticed_of(summaries[crate])
        if functions:
            findings.append({
                "finding": f"no test of `{crate}` notices a change of a function that a rule names",
                "detail": detail_of(functions),
            })
    return findings


def report(output=OUTPUT):
    """Join the summaries of the crates; return 1 if there is any finding."""
    files = {crate: output / f"{crate}.json" for crate in CRATES}
    summaries = {crate: json.loads(file.read_text(encoding="utf-8"))
                 for crate, file in files.items() if file.is_file()}
    findings = findings_of(summaries)
    joined = {"findings": findings, "crates": list(summaries.values())}
    output.mkdir(parents=True, exist_ok=True)
    (output / "report.json").write_text(json.dumps(joined, indent=1), encoding="utf-8")
    for summary in summaries.values():
        print(f"{summary['crate']}: {summary['score']} % of {summary['changes']} changes noticed")
    print(f"{len(findings)} findings")
    return 1 if findings else 0


def main(arguments):
    """Entry point."""
    if arguments == ["report"]:
        return report()
    if len(arguments) == 2 and arguments[0] == "run" and arguments[1] in CRATES:
        return run_crate(arguments[1])
    print(f"usage: mutants.py run <crate> | report\nthe crates are {', '.join(CRATES)}")
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
