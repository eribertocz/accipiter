"""Check `rule-coverage`: every rule of the coverage scope has a case or a test (CFS-4, TST-1.4).

A rule is covered by a conformance case that lists it in `rules`, or by a test whose name starts
with its identifier in lower case, with `-` and `.` written `_` and a letter suffix kept
(`adm_2_4a_...` for ADM-2.4a), optionally after `test_` (CFS-4.2). The tests are the `fn` names
of the Rust files under `crates/` and the `def` names of the Python test files (`test_*.py`,
`openapi_test*.py`) under `scripts/`; files under a `fixtures` directory are invented data and
are not read. A name that starts with a section identifier (`tec_4_...`) cites that section.

- Pull request mode (default, CFS-4.5): fails on a case or a test that cites a rule or a section
  that does not exist, and on an uncovered rule of a version earlier than the workspace version.
  The uncovered rules of the version in progress are listed as pending.
- Release mode (`--release`): also fails on any uncovered rule of the workspace version.
- `--traceability <path>` writes the traceability table of the versions up to the workspace
  version instead (TST-1.4, CFS-6.3): each rule with the cases and tests that cover it.

Rules listed in `spec/coverage/exempt.md` are never required (CFS-4.3).
"""
import dataclasses
import pathlib
import re
import sys
import tomllib

import workspace

RULE_ID = re.compile(r"^[A-Z]+-\d+\.\d+[a-z]?$")
SECTION_ID = re.compile(r"^[A-Z]+-\d+$")
TEST_NAME = re.compile(r"^(?:test_)?([a-z]+)_(\d+)(?:_(\d+[a-z]*))?(?=_|$)")
RUST_FUNCTION = re.compile(r"\bfn\s+([A-Za-z_][A-Za-z0-9_]*)")
PYTHON_METHOD = re.compile(r"^\s*def\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(", re.MULTILINE)
PYTHON_TEST_FILES = ("test_*.py", "openapi_test*.py")
SCOPE_FILE = re.compile(r"^(\d+)\.(\d+)\.(\d+)\.md$")
CASE_DIRECTORIES = (("cases", "*/*.toml"), ("attacks", "*.toml"), ("parity", "*.toml"))
USAGE = "usage: check_rule_coverage.py [--release | --traceability <path>] [--root <path>]"


@dataclasses.dataclass(frozen=True)
class Citation:
    """A case or a test that names a rule or a section."""

    kind: str
    name: str
    location: str
    identifier: str


@dataclasses.dataclass(frozen=True)
class Specification:
    """The rules and sections of the index, the coverage scopes and the exempt rules."""

    rules: frozenset
    sections: frozenset
    scopes: dict
    exempt: frozenset
    version: tuple


def table_rows(text):
    """Yield the cells of every row of the Markdown tables of `text`, header rows included."""
    for line in text.splitlines():
        line = line.strip()
        if line.startswith("|") and not set(line) <= set("|-: "):
            yield [cell.strip() for cell in line.strip("|").split("|")]


def identifiers(cell):
    """Return the identifiers of a cell that lists them separated by commas."""
    return [part.strip() for part in cell.split(",") if RULE_ID.match(part.strip())]


def read_index(root):
    """Return the rules and the sections of the `## Rules` table of `spec/INDEX.md`."""
    text = (root / "spec" / "INDEX.md").read_text(encoding="utf-8")
    rules_part = text.split("\n## Rules\n", 1)[-1].split("\n## ", 1)[0]
    rules, sections = set(), set()
    for cells in table_rows(rules_part):
        if len(cells) >= 3 and SECTION_ID.match(cells[0]):
            sections.add(cells[0])
            rules.update(identifiers(cells[2]))
    return frozenset(rules), frozenset(sections)


def read_scopes(root):
    """Return the rules of each coverage scope, by version, in the order the files list them."""
    scopes = {}
    for path in sorted((root / "spec" / "coverage").glob("*.md")):
        match = SCOPE_FILE.match(path.name)
        if not match:
            continue
        rules = []
        for cells in table_rows(path.read_text(encoding="utf-8")):
            if len(cells) >= 2 and cells[0].startswith("["):
                rules.extend(identifiers(cells[-1]))
        scopes[tuple(int(number) for number in match.groups())] = rules
    return scopes


def read_exempt(root):
    """Return the rules of the first column of `spec/coverage/exempt.md`."""
    path = root / "spec" / "coverage" / "exempt.md"
    if not path.is_file():
        return frozenset()
    rows = table_rows(path.read_text(encoding="utf-8"))
    return frozenset(rule for cells in rows for rule in identifiers(cells[0]))


def read_version(root):
    """Return the workspace version of `Cargo.toml` as three numbers."""
    text = workspace.read_toml(root / "Cargo.toml")["workspace"]["package"]["version"]
    return tuple(int(number) for number in text.split("."))


def read_specification(root):
    """Read everything the check compares the cases and tests with."""
    rules, sections = read_index(root)
    return Specification(rules, sections, read_scopes(root), read_exempt(root), read_version(root))


def is_invented(path, root):
    """Whether `path` is under a `fixtures` directory: invented test data, not tests."""
    return "fixtures" in path.relative_to(root).parts


def case_citations(root, errors):
    """Return the rules each case lists; a case file that is not TOML goes to `errors`."""
    citations = []
    conformance = root / "conformance"
    for directory, pattern in CASE_DIRECTORIES:
        for path in sorted((conformance / directory).glob(pattern)):
            location = path.relative_to(root).as_posix()
            try:
                case = tomllib.loads(path.read_text(encoding="utf-8"))
            except tomllib.TOMLDecodeError:
                errors.append(f"CFS-3.1: {location} is not TOML")
                continue
            name = case.get("id") if isinstance(case.get("id"), str) else location
            rules = case.get("rules") if isinstance(case.get("rules"), list) else []
            citations.extend(Citation("case", name, location, str(rule)) for rule in rules)
    return citations


def test_names(root):
    """Yield the file and the name of every Rust function and Python test method."""
    rust = sorted((root / "crates").rglob("*.rs")) if (root / "crates").is_dir() else []
    python = sorted(
        {path for pattern in PYTHON_TEST_FILES for path in (root / "scripts").rglob(pattern)}
    )
    for paths, pattern in ((rust, RUST_FUNCTION), (python, PYTHON_METHOD)):
        for path in paths:
            if not is_invented(path, root):
                text = path.read_text(encoding="utf-8")
                for name in pattern.findall(text):
                    yield path.relative_to(root).as_posix(), name


def test_identifier(name, prefixes):
    """Return the rule or section identifier a test name starts with, or None (CFS-4.2)."""
    match = TEST_NAME.match(name)
    if not match or match.group(1).upper() not in prefixes:
        return None
    prefix, section, number = match.groups()
    if number is None:
        return f"{prefix.upper()}-{section}"
    return f"{prefix.upper()}-{section}.{number}"


def test_citations(root, specification):
    """Return the identifier each test name starts with."""
    prefixes = {identifier.split("-")[0] for identifier in specification.sections}
    citations = []
    for location, name in test_names(root):
        identifier = test_identifier(name, prefixes)
        if identifier:
            citations.append(Citation("test", name, location, identifier))
    return citations


def citation_errors(citations, specification):
    """Return a message for each citation of a rule or a section that does not exist."""
    messages = []
    for citation in citations:
        known = specification.rules | specification.sections
        if citation.kind == "case":
            known = specification.rules
        if citation.identifier not in known:
            messages.append(
                f"CFS-4.1: {citation.kind} {citation.name} ({citation.location}) cites "
                f"{citation.identifier}, which does not exist"
            )
    return messages


def coverage(citations):
    """Return, for each rule, the sorted cases and tests that cover it."""
    covered = {}
    for citation in citations:
        label = f"case {citation.name}" if citation.kind == "case" else citation.name
        covered.setdefault(citation.identifier, set()).add(label)
    return {rule: sorted(labels) for rule, labels in covered.items()}


def written(version):
    """Return a version as `x.y.z`."""
    return ".".join(str(number) for number in version)


def required_rules(specification):
    """Yield each version up to the workspace version and its rules that are not exempt."""
    for version in sorted(specification.scopes):
        if version <= specification.version:
            rules = specification.scopes[version]
            yield version, [rule for rule in rules if rule not in specification.exempt]


def evaluate(root, release=False):
    """Return the failure messages and the pending rules of the repository at `root`."""
    specification = read_specification(root)
    errors = []
    citations = case_citations(root, errors) + test_citations(root, specification)
    errors.extend(citation_errors(citations, specification))
    covered = coverage(citations)
    pending = []
    for version, rules in required_rules(specification):
        current = version == specification.version
        for rule in rules:
            if rule in covered:
                continue
            if current and not release:
                pending.append(rule)
            else:
                rule_id = "CFS-3.1" if current else "CFS-4.5"
                errors.append(
                    f"{rule_id}: {rule} of {written(version)} has neither a case nor a test"
                )
    return errors, pending


def traceability(root):
    """Return the traceability table of the versions up to the workspace version (TST-1.4)."""
    specification = read_specification(root)
    citations = case_citations(root, []) + test_citations(root, specification)
    covered = coverage(citations)
    lines = [
        f"# Traceability of {written(specification.version)}",
        "",
        "Generated by `just traceability`; never committed. Each rule of the coverage scopes "
        "with the cases and tests that cover it.",
        "",
        "| Rule | Version | Covered by |",
        "|---|---|---|",
    ]
    for version, rules in required_rules(specification):
        for rule in rules:
            cover = ", ".join(f"`{label}`" for label in covered.get(rule, [])) or "none"
            lines.append(f"| {rule} | {written(version)} | {cover} |")
    return "\n".join(lines) + "\n"


def parse_arguments(arguments):
    """Return the mode, the traceability path and the root, or None for a usage error."""
    options = {"release": False, "traceability": None, "root": workspace.REPOSITORY_ROOT}
    remaining = list(arguments)
    while remaining:
        argument = remaining.pop(0)
        if argument == "--release":
            options["release"] = True
        elif argument in ("--traceability", "--root") and remaining:
            options[argument[2:]] = pathlib.Path(remaining.pop(0)).resolve()
        else:
            return None
    if options["release"] and options["traceability"]:
        return None
    return options


def main(arguments):
    """Entry point: print one line, the failures and the pending rules; return 1 on failure."""
    options = parse_arguments(arguments)
    if options is None:
        print(USAGE, file=sys.stderr)
        return 2
    root = options["root"]
    if options["traceability"]:
        path = options["traceability"]
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(traceability(root), encoding="utf-8")
        print("ok traceability")
        return 0
    errors, pending = evaluate(root, release=options["release"])
    print("FAIL rule-coverage" if errors else "ok rule-coverage")
    for message in errors:
        print(message)
    if pending:
        print(f"pending {written(read_version(root))}: {', '.join(pending)}")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
