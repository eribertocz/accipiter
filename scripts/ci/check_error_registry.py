"""Check `error-registry`: the codes the source code emits (ERR-1.2, ERR-1.10).

Every `ACC_[A-Z_]+` literal in a file under `crates/` MUST be a code of
`spec/reference/error-codes.md`, the single registry of Accipiter codes (ERR-1.2), and MUST have
a message in the ERR-1.10 table of `spec/behavior/errors.md`, unless it is an exact identity code
that only the audit log receives (IDN-11.4), a registry code `ACC_IDN_…` whose class is exactly
401 `invalid_token`, or a code that is only an event and never reaches a client: a registry code
whose class starts with `None: it is an event`. A class that only mentions an event, such as
`Event (no error to the client); …`, still needs a message. Each violation is reported with its
file and line.
"""
import re
import sys

import workspace

CODE = re.compile(r"\bACC_[A-Z_]+\b")
REGISTRY_ROW = re.compile(r"^\|\s*`(ACC_[A-Z_]+)`\s*\|")
REGISTRY = ("spec", "reference", "error-codes.md")
ERRORS = ("spec", "behavior", "errors.md")
MESSAGES_START = "**ERR-1.10.**"
MESSAGES_END = "## ERR-2"
EXACT_IDENTITY_CLASS = "401 `invalid_token`"
EVENT_ONLY_CLASS_PREFIX = "None: it is an event"


def code_rows(text):
    """Return the code and the second cell of every table row of `text` that starts with a code."""
    rows = {}
    for line in text.splitlines():
        if match := REGISTRY_ROW.match(line):
            cells = line.strip().strip("|").split("|")
            rows[match.group(1)] = cells[1].strip() if len(cells) > 1 else ""
    return rows


def registry_classes(root):
    """Return the class cell of every code of the registry of the repository at `root`."""
    return code_rows(root.joinpath(*REGISTRY).read_text(encoding="utf-8"))


def registry_codes(root):
    """Return the codes of the registry of the repository at `root`."""
    return set(registry_classes(root))


def exact_identity_codes(classes):
    """Return the exact identity codes of IDN-11.4 among the registry `classes`."""
    return {
        code
        for code, cell in classes.items()
        if code.startswith("ACC_IDN_") and cell == EXACT_IDENTITY_CLASS
    }


def event_only_codes(classes):
    """Return the codes among the registry `classes` that are only events (ERR-1.10)."""
    return {code for code, cell in classes.items() if cell.startswith(EVENT_ONLY_CLASS_PREFIX)}


def message_codes(root):
    """Return the codes of the ERR-1.10 table of the repository at `root`."""
    path = root.joinpath(*ERRORS)
    if not path.is_file():
        return set()
    text = path.read_text(encoding="utf-8")
    start = text.find(MESSAGES_START)
    if start < 0:
        return set()
    end = text.find(MESSAGES_END, start)
    return {code for code, message in code_rows(text[start:end if end >= 0 else None]).items()
            if message}


def source_files(root):
    """Yield every file under `crates/` of the repository at `root`, in a stable order."""
    crates = root / "crates"
    if crates.is_dir():
        yield from sorted(path for path in crates.rglob("*") if path.is_file())


def violations(root):
    """Return one message per code under `crates/` that is not in the registry."""
    classes = registry_classes(root)
    if not classes:
        return ["ERR-1.2: spec/reference/error-codes.md lists no code"]
    with_message = (
        message_codes(root) | exact_identity_codes(classes) | event_only_codes(classes)
    )
    messages = []
    for path in source_files(root):
        try:
            lines = path.read_text(encoding="utf-8").splitlines()
        except UnicodeDecodeError:
            continue
        name = path.relative_to(root).as_posix()
        for number, line in enumerate(lines, start=1):
            for code in CODE.findall(line):
                if code not in classes:
                    messages.append(f"ERR-1.2: {name}:{number}: {code} is not in the registry")
                elif code not in with_message:
                    messages.append(
                        f"ERR-1.10: {name}:{number}: {code} has no message in "
                        "spec/behavior/errors.md"
                    )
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
