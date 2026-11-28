"""Check `error-registry`: the source code emits no code outside the registry (ERR-1.2).

Every `ACC_[A-Z_]+` literal in a file under `crates/` MUST be a code of
`spec/reference/error-codes.md`, the single registry of Accipiter codes. Each literal outside it
is reported with its file and line.
"""
import re
import sys

import workspace

CODE = re.compile(r"\bACC_[A-Z_]+\b")
REGISTRY_ROW = re.compile(r"^\|\s*`(ACC_[A-Z_]+)`\s*\|")
REGISTRY = ("spec", "reference", "error-codes.md")


def registry_codes(root):
    """Return the codes of the registry of the repository at `root`."""
    text = root.joinpath(*REGISTRY).read_text(encoding="utf-8")
    return {match.group(1) for line in text.splitlines() if (match := REGISTRY_ROW.match(line))}


def source_files(root):
    """Yield every file under `crates/` of the repository at `root`, in a stable order."""
    crates = root / "crates"
    if crates.is_dir():
        yield from sorted(path for path in crates.rglob("*") if path.is_file())


def violations(root):
    """Return one message per code under `crates/` that is not in the registry."""
    codes = registry_codes(root)
    if not codes:
        return ["ERR-1.2: spec/reference/error-codes.md lists no code"]
    messages = []
    for path in source_files(root):
        try:
            lines = path.read_text(encoding="utf-8").splitlines()
        except UnicodeDecodeError:
            continue
        name = path.relative_to(root).as_posix()
        for number, line in enumerate(lines, start=1):
            for code in CODE.findall(line):
                if code not in codes:
                    messages.append(f"ERR-1.2: {name}:{number}: {code} is not in the registry")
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
