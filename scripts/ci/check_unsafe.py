"""Check `unsafe`: unsafe code stays inside the one exception of ENG-3.1 (TEC-1.3).

A crate root is the library file and every binary file of a crate. Each one MUST hold the inner
attribute `#![forbid(unsafe_code)]`, and no file of the crate allows unsafe code.

The one exception is `accipiter-windows-acl`, which reads the access control list of a path on
Windows (OPS-4.1, TEC-1.7):

- its `[lints.rust]` set `unsafe_code = "deny"` and its root holds `#![deny(unsafe_code)]`;
- exactly one `allow(unsafe_code, reason = "...")` attribute, on its one allowing module;
- every line with `unsafe` code sits right under a comment block that holds `// SAFETY:`.
"""
import re
import sys

import workspace

EXCEPTION = "accipiter-windows-acl"
FORBID = re.compile(r"^\s*#!\[forbid\(unsafe_code\)\]\s*$", re.M)
DENY = re.compile(r"^\s*#!\[deny\(unsafe_code\)\]\s*$", re.M)
ALLOW = re.compile(r"#!?\[\s*allow\([^\]]*\bunsafe_code\b[^\]]*\]")
REASON = re.compile(r'^#!?\[\s*allow\(\s*unsafe_code\s*,\s*reason\s*=\s*"[^"]+"\s*,?\s*\)\s*\]$')
UNSAFE = re.compile(r"\bunsafe\b")
STRING = re.compile(r'"(?:\\.|[^"\\])*"')
SAFETY = "// SAFETY:"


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


def allow_attributes(crate):
    """Yield `(path, line number, attribute)` for every attribute allowing unsafe code.

    An attribute may span several lines; comment lines are ignored.
    """
    for path in sorted((crate.directory / "src").rglob("*.rs")):
        lines = path.read_text(encoding="utf-8").splitlines()
        text = "\n".join("" if is_comment(line) else line for line in lines)
        for match in ALLOW.finditer(text):
            yield path, text.count("\n", 0, match.start()) + 1, match.group(0)


def is_comment(line):
    """Whether the line holds only a comment."""
    return line.lstrip().startswith("//")


def has_safety_comment(lines, index):
    """Whether the comment block right above line `index` (0-based) holds `// SAFETY:`."""
    index -= 1
    while index >= 0 and is_comment(lines[index]):
        if lines[index].lstrip().startswith(SAFETY):
            return True
        index -= 1
    return False


def unsafe_without_comment(path):
    """Return the 1-based numbers of the lines with unsafe code and no `// SAFETY:` comment."""
    lines = path.read_text(encoding="utf-8").splitlines()
    return [
        index + 1
        for index, line in enumerate(lines)
        if not is_comment(line)
        and UNSAFE.search(STRING.sub('""', line))
        and not has_safety_comment(lines, index)
    ]


def forbidding_violations(root, crate):
    """Return the violations of a crate that forbids unsafe code."""
    messages = []
    for path in crate_roots(crate):
        if not FORBID.search(path.read_text(encoding="utf-8")):
            relative = path.relative_to(root).as_posix()
            messages.append(f"ENG-3.1: {relative} lacks #![forbid(unsafe_code)]")
    for path, number, _ in allow_attributes(crate):
        relative = path.relative_to(root).as_posix()
        messages.append(f"ENG-3.1: {relative}:{number} allows unsafe code; only {EXCEPTION} may")
    return messages


def exception_violations(root, crate):
    """Return the violations of the one crate allowed to use unsafe code."""
    messages = []
    lints = crate.manifest.get("lints", {}).get("rust", {})
    if lints.get("unsafe_code") != "deny":
        relative = (crate.directory / "Cargo.toml").relative_to(root).as_posix()
        messages.append(f'ENG-3.1: {relative} lacks unsafe_code = "deny" in [lints.rust]')
    for path in crate_roots(crate):
        if not DENY.search(path.read_text(encoding="utf-8")):
            relative = path.relative_to(root).as_posix()
            messages.append(f"ENG-3.1: {relative} lacks #![deny(unsafe_code)]")
    allows = list(allow_attributes(crate))
    if len(allows) != 1:
        messages.append(
            f"ENG-3.1: {EXCEPTION} allows unsafe code in {len(allows)} places; "
            "exactly one module may"
        )
    for path, number, attribute in allows:
        if not REASON.match(attribute):
            relative = path.relative_to(root).as_posix()
            messages.append(
                f"ENG-3.1: {relative}:{number} allows unsafe code without a written reason"
            )
    for path in sorted((crate.directory / "src").rglob("*.rs")):
        for number in unsafe_without_comment(path):
            relative = path.relative_to(root).as_posix()
            messages.append(
                f"ENG-3.1: {relative}:{number} has unsafe code without a {SAFETY} comment"
            )
    return messages


def violations(root):
    """Return one message per violation of ENG-3.1 in the workspace at `root`."""
    _, crates = workspace.load(root)
    messages = []
    for crate in crates:
        if crate.name == EXCEPTION:
            messages.extend(exception_violations(root, crate))
        else:
            messages.extend(forbidding_violations(root, crate))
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
