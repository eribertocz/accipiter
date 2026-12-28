"""Check `Cargo.lock` against the RustSec advisory database (CIN-2.1).

Usage: advisories.py <report>

It runs the advisory check of `deny.toml` (TEC-2.3), which fetches the newest database, so an
advisory that the file ignores, with its written reason, is no finding. Each advisory that affects
a dependency is one finding, which names the advisory, the crate and its version; so is each
version that its author withdrew. The findings go to `<report>`, in the form that
`open_findings.py` reads.
"""
import json
import pathlib
import subprocess
import sys

import workspace

COMMAND = ["cargo", "deny", "--locked", "--format", "json", "check", "advisories"]
YANKED = "yanked"


def diagnostics(output):
    """Return what `cargo deny` found wrong: the fields of each diagnostic that is an error."""
    found = []
    for line in output.splitlines():
        try:
            message = json.loads(line)
        except ValueError:
            continue
        fields = message.get("fields", {})
        if message.get("type") == "diagnostic" and fields.get("severity") == "error":
            found.append(fields)
    return found


def crates_of(fields):
    """Return the crates that a diagnostic is about, each with its version, sorted."""
    crates = (graph["Krate"] for graph in fields.get("graphs", []))
    return sorted({f"{crate['name']} {crate['version']}" for crate in crates})


def findings_of(output):
    """Return one finding for each advisory and crate that `cargo deny` reports."""
    findings = {}
    for fields in diagnostics(output):
        advisory = fields.get("advisory") or {}
        if not advisory and fields.get("code") != YANKED:
            continue
        name = advisory.get("id", "a withdrawn version")
        said = advisory.get("title", "Its author withdrew this version from the registry.")
        for crate in crates_of(fields):
            title = f"{name} affects `{crate}`"
            findings[title] = {"finding": title, "detail": said}
    return [findings[title] for title in sorted(findings)]


def check(report, run=subprocess.run):
    """Run the check and write its findings to `report`; return the exit code."""
    report.unlink(missing_ok=True)
    completed = run(COMMAND, cwd=workspace.REPOSITORY_ROOT, stdout=subprocess.PIPE,
                    stderr=subprocess.STDOUT, text=True, check=False)
    if completed.returncode == 0:
        return 0
    findings = findings_of(completed.stdout)
    if not findings:
        print(completed.stdout.rstrip())
        return 1
    report.parent.mkdir(parents=True, exist_ok=True)
    report.write_text(json.dumps({"findings": findings}), encoding="utf-8")
    print("\n".join(finding["finding"] for finding in findings))
    return 1


def main(arguments):
    """Entry point."""
    if len(arguments) != 1:
        print("usage: advisories.py <report>")
        return 2
    return check(pathlib.Path(arguments[0]))


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
