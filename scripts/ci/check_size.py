"""Check `size`: the size limits of code files (ENG-3.5).

- A code file has at most 400 lines, not counting its tests, unless `size-exceptions.toml`
  lists the file.
- No code file has more than 600 lines, tests included, with or without an exception.
- A function longer than 50 lines is reported by the clippy lint `too_many_lines`. Silencing that
  lint on a function is allowed only for a function that `size-exceptions.toml` lists.

Code files are the Rust files under `crates/`. Test code is everything from the first
`#[cfg(test)]` line to the end of the file, and every file under a `tests` or `benches`
directory of a crate.
"""
import re
import sys

import workspace

CODE_LIMIT = 400
FILE_LIMIT = 600
TEST_START = re.compile(r"^\s*#\[cfg\(test\)\]")
LINT_SILENCED = re.compile(r"#\[(?:allow|expect)\([^\]]*clippy::too_many_lines")
FUNCTION = re.compile(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)")
TEST_DIRECTORIES = {"tests", "benches"}


def load_exceptions(root):
    """Return the file exceptions, the function exceptions and the malformed entries."""
    path = root / "size-exceptions.toml"
    entries = workspace.read_toml(path).get("exception", []) if path.is_file() else []
    files, functions, errors = set(), set(), []
    for entry in entries:
        if not entry.get("path") or not str(entry.get("reason", "")).strip():
            errors.append(f"ENG-3.5: size-exceptions.toml entry without path or reason: {entry}")
        elif entry.get("function"):
            functions.add((entry["path"], entry["function"]))
        else:
            files.add(entry["path"])
    return files, functions, errors


def counted_lines(relative, lines):
    """Return how many lines of a code file count toward the 400-line limit."""
    if TEST_DIRECTORIES.intersection(relative.split("/")[2:-1]):
        return 0
    for index, line in enumerate(lines):
        if TEST_START.match(line):
            return index
    return len(lines)


def silenced_functions(lines):
    """Yield the name of every function on which `too_many_lines` is silenced."""
    for index, line in enumerate(lines):
        if LINT_SILENCED.search(line):
            for following in lines[index:]:
                match = FUNCTION.search(following)
                if match:
                    yield match.group(1)
                    break


def file_violations(relative, lines, files, functions):
    """Return the violations of one code file."""
    messages = []
    if len(lines) > FILE_LIMIT:
        messages.append(f"ENG-3.5: {relative} has {len(lines)} lines; no file exceeds {FILE_LIMIT}")
    code = counted_lines(relative, lines)
    if code > CODE_LIMIT and relative not in files:
        messages.append(
            f"ENG-3.5: {relative} has {code} lines of code, over {CODE_LIMIT}, with no exception"
        )
    for name in silenced_functions(lines):
        if (relative, name) not in functions:
            messages.append(f"ENG-3.5: {relative} silences too_many_lines on {name} with no exception")
    return messages


def violations(root):
    """Return one message per size violation under `crates/` of the workspace at `root`."""
    files, functions, messages = load_exceptions(root)
    for path in sorted((root / "crates").rglob("*.rs")):
        relative = path.relative_to(root).as_posix()
        lines = path.read_text(encoding="utf-8").splitlines()
        messages.extend(file_violations(relative, lines, files, functions))
    return messages


def main(arguments):
    """Entry point: print the violations and return 1 if there is any."""
    messages = violations(workspace.root_from_arguments(arguments))
    if messages:
        print("\n".join(messages))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
