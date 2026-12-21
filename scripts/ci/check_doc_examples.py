"""Check part of `test`: every library crate documents its main use with an example (CIN-1.12).

The crate documentation of a library crate is the inner documentation (`//!` lines) of its
library file (`src/lib.rs`, or the `path` of its `[lib]`). It MUST hold at least one code block
that `cargo test --doc` compiles and runs: a fenced block whose language is empty or `rust`,
without `ignore`, `no_run`, `compile_fail` or `should_panic`. `cargo test --locked --doc`, run by
the same recipe, runs the examples; this check fails, naming the crate, when one has none.

Usage: check_doc_examples.py [--root <workspace root>].
"""
import re
import sys

import workspace

FENCE = re.compile(r"^```(?P<attributes>[^`]*)$")
NOT_RUN = {"ignore", "no_run", "compile_fail", "should_panic", "text"}
RUST_ATTRIBUTES = {"", "rust", "edition2015", "edition2018", "edition2021", "edition2024"}


def crate_documentation(text):
    """Return the lines of the inner documentation of a crate root, without `//!`."""
    lines = []
    for line in text.splitlines():
        stripped = line.strip()
        if stripped.startswith("//!"):
            lines.append(stripped[3:].removeprefix(" "))
    return lines


def runs(attributes):
    """Whether a fenced block with these attributes is compiled and run as an example."""
    names = {name.strip() for name in attributes.split(",")}
    if names & NOT_RUN:
        return False
    return names <= RUST_ATTRIBUTES


def has_running_example(text):
    """Whether the crate documentation of `text` holds a code block that runs."""
    inside = False
    for line in crate_documentation(text):
        fence = FENCE.match(line.strip())
        if not fence:
            continue
        if not inside and runs(fence.group("attributes")):
            return True
        inside = not inside
    return False


def library_file(crate):
    """Return the library file of a crate, or None for a crate with no library."""
    path = crate.directory / crate.manifest.get("lib", {}).get("path", "src/lib.rs")
    return path if path.is_file() else None


def violations(root):
    """Return one message per library crate of the workspace at `root` with no running example."""
    _, crates = workspace.load(root)
    messages = []
    for crate in crates:
        path = library_file(crate)
        if path and not has_running_example(path.read_text(encoding="utf-8")):
            relative = path.relative_to(root).as_posix()
            messages.append(
                f"CIN-1.12: {crate.name} has no running example in the documentation of {relative}"
            )
    return messages


def main(arguments):
    """Entry point: print every violation and return 1 if there is any."""
    found = violations(workspace.root_from_arguments(arguments))
    for message in found:
        print(message)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
