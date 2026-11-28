"""Check the approved list and the pinning of direct dependencies (TEC-2.1, OPS-6.1, OPS-6.3).

- Every direct dependency of a workspace crate, other than another workspace crate, MUST be on
  the approved list of `deny.toml`, between the markers `approved-direct-dependencies-begin` and
  `approved-direct-dependencies-end`, one `# - <crate name>: <reason>` line per crate.
- Every version requirement, in `[workspace.dependencies]` and in each crate, is exact: `=x.y.z`.
"""
import re
import sys

import workspace

BEGIN = "approved-direct-dependencies-begin"
END = "approved-direct-dependencies-end"
ENTRY = re.compile(r"^#\s*-\s*([A-Za-z0-9_-]+)\s*:\s*\S")
EXACT = re.compile(r"^=\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?$")


def approved_list(deny_text):
    """Return the approved crate names, or None if the markers are missing or malformed."""
    lines = [line.strip() for line in deny_text.splitlines()]
    if f"# {BEGIN}" not in lines or f"# {END}" not in lines:
        return None
    start, end = lines.index(f"# {BEGIN}"), lines.index(f"# {END}")
    if end < start:
        return None
    names = set()
    for line in lines[start + 1:end]:
        match = ENTRY.match(line)
        if not match:
            return None
        names.add(match.group(1))
    return names


def pinning_violations(owner, key, specification):
    """Return a message if a dependency entry has a version requirement that is not exact."""
    if isinstance(specification, str):
        specification = {"version": specification}
    version = specification.get("version")
    if version is not None and not EXACT.match(version):
        return [f"OPS-6.3: {owner} requires {key} = \"{version}\"; versions are pinned as =x.y.z"]
    return []


def violations(root):
    """Return one message per unapproved or unpinned direct dependency of the workspace."""
    root_manifest, crates = workspace.load(root)
    approved = approved_list((root / "deny.toml").read_text(encoding="utf-8"))
    if approved is None:
        return [f"TEC-2.1: deny.toml has no well-formed approved list between {BEGIN} and {END}"]
    members = {crate.name for crate in crates}
    messages = []
    shared = root_manifest.get("workspace", {}).get("dependencies", {})
    for key, specification in shared.items():
        messages.extend(pinning_violations("the workspace", key, specification))
    for crate in crates:
        for table in workspace.dependency_tables(crate.manifest):
            for key, specification in table.items():
                messages.extend(pinning_violations(crate.name, key, specification))
        for dependency in crate.dependencies:
            if dependency.name not in members and dependency.name not in approved:
                messages.append(
                    f"TEC-2.1: {crate.name} depends on {dependency.name}, "
                    "which is not approved in deny.toml"
                )
    return sorted(set(messages))


def main(arguments):
    """Entry point: print the violations and return 1 if there is any."""
    messages = violations(workspace.root_from_arguments(arguments))
    if messages:
        print("\n".join(messages))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
