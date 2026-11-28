"""What the pull request guards read: the event, the branch, the linked issue and git history."""
import enum
import json
import os
import pathlib
import re
import subprocess

REPOSITORY_ROOT = pathlib.Path(__file__).resolve().parents[2]
SCOPE_FILE = REPOSITORY_ROOT / ".github" / "specification-scope.txt"
ISSUE_BRANCH = re.compile(r"^issue-[0-9]+-[a-z0-9-]+$")
SPEC_BRANCH = re.compile(r"^spec/[a-z0-9-]+$")
LINKED_ISSUE = re.compile(r"\bCloses #([0-9]+)\b", re.IGNORECASE)
HEADING = re.compile(r"^## (.+?)\s*$")
LIST_ENTRY = re.compile(r"^\s*[-*]\s+`?([^`\s]+)`?")
SHORT_SHA = 12


class BranchKind(enum.Enum):
    """The two kinds of branch of FLU-3.3; the value is the label their issue carries."""

    IMPLEMENTATION = "impl"
    SPECIFICATION = "spec"


def branch_kind(name):
    """Return the kind of a branch, or None when its name has neither allowed form."""
    if ISSUE_BRANCH.match(name):
        return BranchKind.IMPLEMENTATION
    if SPEC_BRANCH.match(name):
        return BranchKind.SPECIFICATION
    return None


def branch_violation(name):
    """Return the FLU-3.3 message for a branch of neither kind."""
    return f"FLU-3.3: branch '{name}' is neither issue-<number>-<short-name> nor spec/<topic>"


def linked_issues(body):
    """Return the distinct issue numbers that the description names with `Closes #<number>`."""
    return sorted({int(number) for number in LINKED_ISSUE.findall(body or "")})


def linked_issue_violation(kind, issues):
    """Return the CIN-3.5 message when the description names the wrong number of issues."""
    if len(issues) > 1:
        named = ", ".join(f"#{number}" for number in issues)
        return f"CIN-3.5: the description names more than one issue: {named}"
    if not issues and kind is BranchKind.IMPLEMENTATION:
        return "CIN-3.5: the description names no issue with 'Closes #<number>'"
    return None


def parse_scope(text):
    """Return the entries of the scope file: blank lines and `#` lines are ignored."""
    lines = (line.strip() for line in text.splitlines())
    return tuple(line for line in lines if line and not line.startswith("#"))


def read_scope(path=SCOPE_FILE):
    """Return the entries of `.github/specification-scope.txt`."""
    return parse_scope(path.read_text(encoding="utf-8"))


def covered(path, entries):
    """Whether an entry covers the path: `dir/` covers everything below it, a file only itself."""
    return any(
        path.startswith(entry) if entry.endswith("/") else path == entry for entry in entries
    )


def issue_files(body):
    """Return the entries of the `## Files` section of an issue body."""
    entries, inside = [], False
    for line in (body or "").splitlines():
        heading = HEADING.match(line)
        if heading:
            inside = heading.group(1) == "Files"
            continue
        entry = LIST_ENTRY.match(line) if inside else None
        if entry:
            entries.append(entry.group(1))
    return tuple(entries)


def load_event():
    """Return the `pull_request` event that triggered the workflow."""
    with open(os.environ["GITHUB_EVENT_PATH"], encoding="utf-8") as file:
        return json.load(file)


def _git(*arguments):
    """Run git in the repository and return its standard output."""
    completed = subprocess.run(
        ["git", *arguments],
        cwd=REPOSITORY_ROOT,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
        check=True,
    )
    return completed.stdout


def event_range(event):
    """Return the base and head commits of the pull request."""
    pull = event["pull_request"]
    return pull["base"]["sha"], pull["head"]["sha"]


def changed_paths(base, head):
    """Return every path the pull request adds, changes or removes; a rename gives both paths."""
    output = _git("diff", "--name-only", "--no-renames", "-z", f"{base}...{head}")
    return sorted(path for path in output.split("\0") if path)


def commits(base, head):
    """Return `(sha, message)` for every commit reachable from head and not from base."""
    output = _git("log", "--format=%H%x00%B%x1e", f"{base}..{head}")
    records = (record.strip("\n") for record in output.split("\x1e"))
    pairs = (record.split("\0", 1) for record in records if record)
    return [(sha, message) for sha, message in pairs]


def short(sha):
    """Return the abbreviated form of a commit hash used in messages."""
    return sha[:SHORT_SHA]
