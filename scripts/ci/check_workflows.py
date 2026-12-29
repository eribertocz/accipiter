"""Check the GitHub workflows: pins (CIN-1.3), superseded runs (CIN-1.4), caches and time limits
(CIN-1.8), and the packages they install (CIN-1.14).

Every `uses:` in a workflow file of `.github/workflows/` MUST name its action as
`<owner>/<repository>[/<path>]@<40 hexadecimal characters>`. A tag, a branch, an abbreviated hash,
a local action or a container reference fails (continuous-integration.md case 3). The one
exception is a job that calls a workflow of the same directory, `uses: ./.github/workflows/<file>`,
as the release calls `ci.yml` on the tag commit (CIN-4.3): it runs the file of the same commit,
which nothing can move.

No `actions/cache` step (including `actions/cache/restore` and `actions/cache/save`) may list a
path with a `target` component: a restored build directory can hold artifacts newer, by file time,
than the checked-out sources, so cargo takes them as fresh and checks run on stale code. Only the
cargo registry, the git databases and tools keyed on exact versions are cached. The `key:` of
every cache step depends on a lock file or a tool version: it calls `hashFiles(...)` or names an
`env.<NAME>_VERSION` (CIN-1.8).

The compiled third-party dependencies are cached only by `Swatinem/rust-cache`, which keys its
cache by the job, the platform, `rust-toolchain.toml` and `Cargo.lock`, and removes the crates of
the workspace before saving. Every such step MUST write the cache only on `main`
(`save-if: ${{ github.ref == 'refs/heads/main' }}`), so that a pull request only reads it, and
MUST NOT turn on `cache-all-crates` or `cache-workspace-crates` (CIN-1.8, case 24).

Every job has a time limit, `timeout-minutes` (CIN-1.8, continuous-integration.md case 19), except
a job that calls a workflow, which GitHub refuses one: every job of the called workflow has its
own.

Every workflow that runs on `pull_request` has a top-level `concurrency` whose group is keyed by
the workflow and the pull request and cancels the run in progress (CIN-1.4, case 12). When the
same workflow also runs on `push`, the group falls back to the branch and only pull requests
cancel, so a started run on `main` goes on and only the newest push waits (case 20). A workflow
that no pull request triggers, such as the release on a tag or a schedule, is not grouped.

A workflow installs a Python package only with `pip install --require-hashes`, which refuses one
without its SHA-256, and an npm package only with `npm ci`, which refuses one that differs from the
integrity of its lock file; `npm install` and `npx` take what the registry gives (CIN-1.14).

The workflows are read as text: the standard library has no YAML parser, and the checks need only
the top-level keys, the job keys and the keys of one step.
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
KEY_KEY = re.compile(r"^\s*key\s*:\s*(?P<value>.*)$")
VERSIONED_KEY = re.compile(r"hashFiles\(|env\.[A-Z0-9_]*VERSION\b")
DEPENDENCY_CACHE_ACTION = re.compile(r"^Swatinem/rust-cache@")
INPUT_KEY = re.compile(r"^\s+(?P<key>[A-Za-z0-9_-]+)\s*:\s*(?P<value>.*)$")
SAVE_ON_MAIN_ONLY = "${{ github.ref == 'refs/heads/main' }}"
WORKSPACE_CRATE_INPUTS = ("cache-all-crates", "cache-workspace-crates")
TOP_LEVEL_KEY = re.compile(r"^(?P<key>[A-Za-z0-9_-]+)\s*:\s*(?P<value>.*)$")
JOB_KEY = re.compile(r"^  (?P<key>[A-Za-z0-9_-]+)\s*:\s*$")
TIMEOUT_KEY = re.compile(r"^    timeout-minutes\s*:\s*\S")
LOCAL_WORKFLOW = re.compile(r"^\./\.github/workflows/[A-Za-z0-9_.-]+\.ya?ml$")
CALLED_WORKFLOW = re.compile(r"^    uses\s*:\s*(?P<value>.*)$")
NESTED_KEY = re.compile(r"^  (?P<key>[A-Za-z0-9_-]+)\s*:\s*(?P<value>.*)$")
PULL_REQUEST_TRIGGER = "pull_request"
PUSH_TRIGGER = "push"
PULL_REQUEST_GROUP = ("github.workflow", "github.event.pull_request.number")
BRANCH_GROUP = "github.ref"
PIP_INSTALL = re.compile(r"\b(?:pip[0-9.]*[\"']?|uv)\s+(?:\S+\s+)*?install\b|\buv\s+add\b|\bpipx\b")
NPM_INSTALL = re.compile(r"\bnpm\s+(?:install|i|add|exec)\b|\bnpx\b")
CANCEL_PULL_REQUESTS_ONLY = "${{ github.event_name == 'pull_request' }}"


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
                        f"CIN-1.8: {path.name}:{number} caches the build directory {cached}, "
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
            called = CALLED_WORKFLOW.match(line) and LOCAL_WORKFLOW.match(reference)
            if not PINNED.match(reference) and not called:
                messages.append(
                    f"CIN-1.3: {path.name}:{number} uses {reference}, "
                    "not pinned by a full commit hash"
                )
    return messages


def unversioned_cache_keys(directory):
    """Return one message per cache step whose key depends on no lock file or tool version."""
    messages = []
    for path in workflow_files(directory):
        lines = path.read_text(encoding="utf-8").splitlines()
        for index, line in enumerate(lines):
            match = USES.match(line)
            if match is None or not CACHE_ACTION.match(action_reference(match.group("value"))):
                continue
            start, end = step_bounds(lines, index)
            for inner in range(start, end):
                key = KEY_KEY.match(lines[inner].replace("- ", "  ", 1))
                value = unquoted(key.group("value")) if key is not None else ""
                if key is not None and not VERSIONED_KEY.search(value):
                    messages.append(
                        f"CIN-1.8: {path.name}:{inner + 1} cache key {value} "
                        "depends on no lock file or tool version"
                    )
    return messages


def step_inputs(lines, start, end):
    """Return `{key: (line number, value)}` for the keys of one step."""
    inputs = {}
    for index in range(start, end):
        match = INPUT_KEY.match(lines[index].replace("- ", "  ", 1))
        if match is not None:
            inputs[match.group("key")] = (index + 1, unquoted(match.group("value")))
    return inputs


def dependency_cache_problems(name, lines, index):
    """Return the messages of one dependency cache step whose `uses:` is at line `index`."""
    inputs = step_inputs(lines, *step_bounds(lines, index))
    messages = []
    if inputs.get("save-if", (0, ""))[1] != SAVE_ON_MAIN_ONLY:
        messages.append(
            f"CIN-1.8: {name}:{index + 1} writes the dependency cache outside main; "
            f"save-if must be {SAVE_ON_MAIN_ONLY}"
        )
    for key in WORKSPACE_CRATE_INPUTS:
        number, value = inputs.get(key, (0, "false"))
        if value.lower() == "true":
            messages.append(f"CIN-1.8: {name}:{number} caches the crates of the workspace")
    return messages


def dependency_cache_writes(directory):
    """Return one message per dependency cache that a pull request writes or that holds the
    crates of the workspace."""
    messages = []
    for path in workflow_files(directory):
        lines = path.read_text(encoding="utf-8").splitlines()
        for index, line in enumerate(lines):
            match = USES.match(line)
            if match and DEPENDENCY_CACHE_ACTION.match(action_reference(match.group("value"))):
                messages.extend(dependency_cache_problems(path.name, lines, index))
    return messages


def top_level_block(lines, name):
    """Return the inline value and the indented lines of one top-level key, or None if absent."""
    for index, line in enumerate(lines):
        match = TOP_LEVEL_KEY.match(line)
        if match is None or match.group("key") != name:
            continue
        block = []
        for inner in lines[index + 1:]:
            if inner.strip() and not inner.startswith(" "):
                break
            if inner.strip() and not inner.lstrip().startswith("#"):
                block.append(inner)
        return unquoted(match.group("value")), block
    return None


def job_blocks(lines):
    """Return `(name, line number, lines)` for every job of a workflow, in order."""
    jobs, inside = [], False
    for index, line in enumerate(lines):
        if line.strip() and not line.startswith(" "):
            inside = line.startswith("jobs:")
            continue
        if not inside:
            continue
        match = JOB_KEY.match(line)
        if match is not None:
            jobs.append((match.group("key"), index + 1, []))
        elif jobs:
            jobs[-1][2].append(line)
    return jobs


def missing_time_limits(directory):
    """Return one message per job without `timeout-minutes`."""
    messages = []
    for path in workflow_files(directory):
        lines = path.read_text(encoding="utf-8").splitlines()
        for name, number, block in job_blocks(lines):
            calls_workflow = any(CALLED_WORKFLOW.match(line) for line in block)
            if not calls_workflow and not any(TIMEOUT_KEY.match(line) for line in block):
                messages.append(f"CIN-1.8: {path.name}:{number} job {name} has no timeout-minutes")
    return messages


def triggers(lines):
    """Return the names of the events a workflow runs on."""
    on_block = top_level_block(lines, "on")
    if on_block is None:
        return set()
    value, block = on_block
    names = set(re.findall(r"[A-Za-z_]+", value))
    names.update(
        match.group("key") for match in (NESTED_KEY.match(line) for line in block) if match
    )
    return names


def nested_values(block):
    """Return the scalar values of the keys directly under one top-level key."""
    matches = (NESTED_KEY.match(line) for line in block)
    return {match.group("key"): unquoted(match.group("value")) for match in matches if match}


def concurrency_problem(events, concurrency):
    """Return what is wrong with the concurrency of a workflow run on `events`, or None."""
    pull_requests, pushes = PULL_REQUEST_TRIGGER in events, PUSH_TRIGGER in events
    if not pull_requests:
        return "groups runs that no pull request triggers" if concurrency is not None else None
    if concurrency is None:
        return "runs on pull_request without concurrency"
    values = nested_values(concurrency[1])
    group, cancel = values.get("group", ""), values.get("cancel-in-progress", "")
    if not all(part in group for part in PULL_REQUEST_GROUP):
        return "has a concurrency group not keyed by workflow and pull request"
    if pushes and BRANCH_GROUP not in group:
        return "has a concurrency group not keyed by branch on push"
    expected = CANCEL_PULL_REQUESTS_ONLY if pushes else "true"
    if cancel != expected:
        return f"has cancel-in-progress {cancel or '(none)'}, expected {expected}"
    return None


def superseded_runs(directory):
    """Return one message per workflow whose concurrency breaks CIN-1.4."""
    messages = []
    for path in workflow_files(directory):
        lines = path.read_text(encoding="utf-8").splitlines()
        problem = concurrency_problem(triggers(lines), top_level_block(lines, "concurrency"))
        if problem is not None:
            messages.append(f"CIN-1.4: {path.name} {problem}")
    return messages


def unverified_packages(directory):
    """Return one message per command that installs a package without the hash it must have."""
    messages = []
    for path in workflow_files(directory):
        text = path.read_text(encoding="utf-8")
        # A command that goes on in the next line is one command; its first line gives the number.
        joined = re.sub(r"\\\n", lambda _: "\\\v", text)
        number = 1
        for line in joined.split("\n"):
            command = "" if line.lstrip().startswith("#") else line
            if PIP_INSTALL.search(command) and "--require-hashes" not in command:
                messages.append(f"CIN-1.14: {path.name}:{number} installs Python packages without "
                                "--require-hashes")
            if NPM_INSTALL.search(command):
                messages.append(f"CIN-1.14: {path.name}:{number} installs npm packages without "
                                "their lock file")
            number += 1 + line.count("\v")
    return messages


def violations(directory):
    """Return the messages of every check, for every workflow of one directory."""
    return (
        unpinned_actions(directory)
        + superseded_runs(directory)
        + cached_build_directories(directory)
        + unversioned_cache_keys(directory)
        + dependency_cache_writes(directory)
        + missing_time_limits(directory)
        + unverified_packages(directory)
    )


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
