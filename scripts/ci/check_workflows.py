"""Check the GitHub workflows: actions pinned by hash (CIN-1.3), no cached build directory (CIN-1.2).

Every `uses:` in a workflow file of `.github/workflows/` MUST name its action as
`<owner>/<repository>[/<path>]@<40 hexadecimal characters>`. A tag, a branch, an abbreviated hash,
a local action or a container reference fails (continuous-integration.md case 3).

No `actions/cache` step (including `actions/cache/restore` and `actions/cache/save`) may list a
path with a `target` component: a restored build directory can hold artifacts newer, by file time,
than the checked-out sources, so cargo takes them as fresh and checks run on stale code. Only the
cargo registry, the git databases and tools keyed on exact versions are cached.
"""
import pathlib
import re
import sys

import workspace

USES = re.compile(r"^\s*(?:-\s+)?uses\s*:\s*(?P<value>.*)$")
PINNED = re.compile(r"^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+(?:/[^@\s]+)?@[0-9a-f]{40}$")
WORKFLOW_SUFFIXES = (".yml", ".yaml")
CACHE_ACTION = re.compile(r"^actions/cache(?:/(?:restore|save))?@")
PATH_KEY = re.compile(r"^(?P<indent>\s*)path\s*:\s*(?P<value>.*)$")
BLOCK_INDICATORS = ("|", "|-", "|+", ">", ">-", ">+")
BUILD_DIRECTORY = "target"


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


def indentation(line):
    """Return the number of leading spaces of a line."""
    return len(line) - len(line.lstrip(" "))


def step_bounds(lines, index):
    """Return the first and the past-the-end line indexes of the step holding line `index`."""
    key_indent = indentation(lines[index].replace("- ", "  ", 1))
    start = index
    while start > 0 and not lines[start].lstrip(" ").startswith("- "):
        start -= 1
    end = index + 1
    while end < len(lines) and (not lines[end].strip() or indentation(lines[end]) >= key_indent):
        end += 1
    return start, end


def unquoted(value):
    """Return a scalar without its comment and surrounding quotes."""
    value = value.split(" #", 1)[0].strip()
    if len(value) >= 2 and value[0] == value[-1] and value[0] in "\"'":
        value = value[1:-1].strip()
    return value


def cache_paths(lines, start, end):
    """Return `(line number, path)` for every path listed under `path:` in one step."""
    entries = []
    for index in range(start, end):
        match = PATH_KEY.match(lines[index].replace("- ", "  ", 1))
        if match is None:
            continue
        value = unquoted(match.group("value"))
        if value and value not in BLOCK_INDICATORS:
            entries.append((index + 1, value))
            continue
        path_indent = len(match.group("indent"))
        for inner in range(index + 1, end):
            if not lines[inner].strip():
                continue
            if indentation(lines[inner]) <= path_indent:
                break
            entries.append((inner + 1, unquoted(lines[inner].lstrip(" -"))))
    return entries


def names_build_directory(path):
    """Return whether one cached path has the build directory as a component."""
    return BUILD_DIRECTORY in re.split(r"[/\\]", path)


def cached_build_directories(directory):
    """Return one message per cached path of an `actions/cache` step that holds `target`."""
    messages = []
    for path in workflow_files(directory):
        lines = path.read_text(encoding="utf-8").splitlines()
        for index, line in enumerate(lines):
            match = USES.match(line)
            if match is None or not CACHE_ACTION.match(action_reference(match.group("value"))):
                continue
            start, end = step_bounds(lines, index)
            for number, cached in cache_paths(lines, start, end):
                if names_build_directory(cached):
                    messages.append(
                        f"CIN-1.2: {path.name}:{number} caches the build directory {cached}, "
                        "whose stale artifacts cargo can take as fresh"
                    )
    return messages


def unpinned_actions(directory):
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


def violations(directory):
    """Return the messages of both checks, pins first, for every workflow of one directory."""
    return unpinned_actions(directory) + cached_build_directories(directory)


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
