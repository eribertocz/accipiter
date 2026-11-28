"""Check that every action of the GitHub workflows is pinned by a full commit hash (CIN-1.3).

Every `uses:` in a workflow file of `.github/workflows/` MUST name its action as
`<owner>/<repository>[/<path>]@<40 hexadecimal characters>`. A tag, a branch, an abbreviated hash,
a local action or a container reference fails (continuous-integration.md case 3).
"""
import pathlib
import re
import sys

import workspace

USES = re.compile(r"^\s*(?:-\s+)?uses\s*:\s*(?P<value>.*)$")
PINNED = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+(?:/[^@\s]+)?@[0-9a-f]{40}$")
WORKFLOW_SUFFIXES = (".yml", ".yaml")


def workflow_files(directory):
    """Return the workflow files of one directory, sorted by name."""
    if not directory.is_dir():
        return []
    return sorted(path for path in directory.iterdir() if path.suffix in WORKFLOW_SUFFIXES)


def action_reference(value):
    """Return the action reference of a `uses:` value, without comment or quotes."""
    reference = value.split(" #", 1)[0].strip()
    if len(reference) >= 2 and reference[0] == reference[-1] and reference[0] in "\"'":
        reference = reference[1:-1].strip()
    return reference


def violations(directory):
    """Return one message per `uses:` that is not pinned by a full commit hash."""
    messages = []
    for path in workflow_files(directory):
        lines = path.read_text(encoding="utf-8").splitlines()
        for number, line in enumerate(lines, start=1):
            match = USES.match(line)
            if match is None:
                continue
            reference = action_reference(match.group("value"))
            if not PINNED.match(reference):
                messages.append(
                    f"CIN-1.3: {path.name}:{number} uses {reference}, "
                    "not pinned by a full commit hash"
                )
    return messages


def main(arguments):
    """Entry point: print the violations and return 1 if there is any."""
    if len(arguments) == 2 and arguments[0] == "--directory":
        directory = pathlib.Path(arguments[1]).resolve()
    else:
        directory = workspace.REPOSITORY_ROOT / ".github" / "workflows"
    messages = violations(directory)
    if messages:
        print("\n".join(messages))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
