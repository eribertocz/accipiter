"""Check `unsafe`: every crate root of the workspace forbids unsafe code (ENG-3.1, TEC-1.3).

A crate root is the library file and every binary file of a crate. Each one MUST hold the inner
attribute `#![forbid(unsafe_code)]`.
"""
import re
import sys

import workspace

FORBID = re.compile(r"^\s*#!\[forbid\(unsafe_code\)\]\s*$", re.M)


def crate_roots(crate):
    """Yield the library and binary root files of one crate."""
    manifest = crate.manifest
    library = crate.directory / manifest.get("lib", {}).get("path", "src/lib.rs")
    if library.is_file():
        yield library
    binaries = [crate.directory / binary["path"] for binary in manifest.get("bin", []) if "path" in binary]
    if not binaries and (crate.directory / "src/main.rs").is_file():
        binaries.append(crate.directory / "src/main.rs")
    binaries.extend(sorted((crate.directory / "src/bin").glob("*.rs")))
    yield from binaries


def violations(root):
    """Return one message per crate root that does not forbid unsafe code."""
    _, crates = workspace.load(root)
    messages = []
    for crate in crates:
        for path in crate_roots(crate):
            if not FORBID.search(path.read_text(encoding="utf-8")):
                relative = path.relative_to(root).as_posix()
                messages.append(f"ENG-3.1: {relative} lacks #![forbid(unsafe_code)]")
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
