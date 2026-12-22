"""Check `spec-structure`: the structure of the specification (CNV, the README of `spec/`).

`scripts/build_index.py --check` and `scripts/check_examples.py` run beside this script. It checks:

- size: no specification file (`spec/**/*.md`) exceeds 500 lines;
- template: in every rule file (a file with a `## <PREFIX>-<n>` section, except `README.md` and
  the top-level numbered files), `## Purpose` is the first section, `## Depends on` the second,
  and an `## Open verification` section is the last one;
- reference: every reference with a prefix of the CNV-2.3 table names a rule or a section that
  exists; files under `decisions/` are not checked;
- coverage: every rule is in exactly one of `coverage/<version>.md` and `coverage/exempt.md`;
- count: the counts of `coverage/README.md` and of the first paragraph of each version file;
- rule size: a rule, from its identifier to the end of its line, has at most 2,000 characters
  (CNV-2.4);
- mark to verify: no `[To verify]` mark stands in a delivered rule, that is a rule of a version
  earlier than the workspace version of `Cargo.toml` (CFS-4.5) or an exempt rule (CFS-4.3), in
  its text (its line and the indented lines under it) or in a table row of its own file that
  cites it; with `--release`, the rules of the workspace version count as delivered too
  (CNV-2.5). A mark in inline code (`` `[To verify]` ``) names the mark and is not one.

Usage: check_spec_structure.py [--release].

Rules and sections are found with the patterns of `scripts/build_index.py`, so that both agree.
"""
import pathlib
import re
import sys

import pull_request
import workspace

sys.path.insert(0, str(pull_request.REPOSITORY_ROOT / "scripts"))
import build_index  # Imported after the path: its patterns are the one definition of a rule.

SPECIFICATION = pull_request.REPOSITORY_ROOT / "spec"
LINE_LIMIT = 500
FENCE = re.compile(r"^```.*?^```", re.M | re.S)
HEADING = re.compile(r"^## (.+?)\s*$", re.M)
PREFIX_CELL = re.compile(r"^[A-Z]{3}$")
RULE_ID = re.compile(r"\b[A-Z]{3}-\d+(?:\.\d+[a-z]?)?\b")
VERSION_FILE = re.compile(r"^\d+\.\d+\.\d+\.md$")
STATED_COUNT = re.compile(r":\s*(\d+)\.")
LINK_TARGET = re.compile(r"\]\(([^)]+\.md)\)")
FIRST_SECTIONS = ["Purpose", "Depends on"]
LAST_SECTION = "Open verification"
COVERAGE = pathlib.PurePosixPath("coverage")
EXEMPT = COVERAGE / "exempt.md"
COVERAGE_README = COVERAGE / "README.md"
RULE_CHARACTER_LIMIT = 2000
TO_VERIFY = "[To verify]"
INLINE_CODE = re.compile(r"`[^`\n]*`")


def load(root=SPECIFICATION):
    """Return every specification file, by its path relative to `spec/`."""
    return {
        pathlib.PurePosixPath(path.relative_to(root).as_posix()): path.read_text(encoding="utf-8")
        for path in sorted(root.rglob("*.md"))
    }


def table_rows(text):
    """Return the cells of every row of every Markdown table in the text."""
    return [
        [cell.strip() for cell in line.strip().strip("|").split("|")]
        for line in text.splitlines()
        if line.startswith("|") and not re.match(r"^\|[\s|:-]+\|$", line.strip())
    ]


def size_violations(files):
    """Return the files over the line limit."""
    return [
        f"size: {path} has {len(text.splitlines())} lines; "
        f"no specification file exceeds {LINE_LIMIT}"
        for path, text in files.items()
        if len(text.splitlines()) > LINE_LIMIT
    ]


def is_rule_file(path, text):
    """Whether the template applies: a `## <PREFIX>-<n>` section, not README.md nor 0n-*.md."""
    top_level = len(path.parts) == 1
    if top_level and (path.name == "README.md" or path.name[:1].isdigit()):
        return False
    return bool(build_index.SECTION.search(FENCE.sub("", text)))


def template_violations(files):
    """Return the rule files whose sections are not in the order of the template."""
    found = []
    for path, text in files.items():
        if not is_rule_file(path, text):
            continue
        sections = HEADING.findall(FENCE.sub("", text))
        if sections[:2] != FIRST_SECTIONS:
            first = ", ".join(f"'{name}'" for name in sections[:2])
            found.append(
                f"template: {path} starts with {first}; it must start with 'Purpose', 'Depends on'"
            )
        if LAST_SECTION in sections and sections[-1] != LAST_SECTION:
            found.append(
                f"template: {path} has '{LAST_SECTION}' before '{sections[-1]}'; it must be last"
            )
    return found


def prefixes(files):
    """Return the prefixes of the CNV-2.3 table of `README.md`."""
    text = files.get(pathlib.PurePosixPath("README.md"), "")
    start = text.find("**CNV-2.3.**")
    table = text[start:].split("\n## ", 1)[0] if start >= 0 else ""
    return {cell for row in table_rows(table) for cell in row if PREFIX_CELL.match(cell)}


def definitions(files):
    """Return the rules and the sections that the specification defines."""
    rules, sections = set(), set()
    for path, text in files.items():
        if path.parts[0] in build_index.SKIP_DIRS or path.name == "INDEX.md":
            continue
        rules |= set(build_index.RULE.findall(text)) | set(build_index.RULE_ROW.findall(text))
        sections |= {section for section, _ in build_index.SECTION.findall(text)}
    return rules, sections


def reference_violations(files, rules, sections):
    """Return the references to a rule or a section that does not exist."""
    allowed = prefixes(files)
    found = []
    for path, text in files.items():
        if path.parts[0] == "decisions":
            continue
        cited = dict.fromkeys(match.group() for match in RULE_ID.finditer(text))
        found += [
            f"reference: {path} cites {reference}, which does not exist"
            for reference in cited
            if reference.split("-")[0] in allowed and reference not in rules | sections
        ]
    return found


def coverage_lists(files):
    """Return the rules each coverage file lists, in order, by file."""
    lists = {}
    for path, text in files.items():
        if path.parent != COVERAGE or not (VERSION_FILE.match(path.name) or path == EXEMPT):
            continue
        column = 0 if path == EXEMPT else 1
        lists[path] = [
            rule for row in table_rows(text) if len(row) > column
            for rule in RULE_ID.findall(row[column])
        ]
    return lists


def coverage_violations(lists, rules):
    """Return the rules in no coverage file or in more than one, and entries that are not rules."""
    where = {}
    found = []
    for path, listed in sorted(lists.items(), key=lambda item: str(item[0])):
        for rule in listed:
            where.setdefault(rule, []).append(str(path))
            if rule not in rules:
                found.append(f"coverage: {path} lists {rule}, which is not a rule")
    for rule in sorted(rules, key=build_index.rule_key):
        paths = where.get(rule, [])
        if not paths:
            found.append(f"coverage: {rule} is in no coverage file")
        elif len(paths) > 1:
            found.append(f"coverage: {rule} is in {' and '.join(paths)}")
    return found


def stated_count(text):
    """Return the count stated in the first paragraph after the title, or None."""
    paragraphs = [part for part in re.split(r"\n\s*\n", text) if part.strip()]
    body = [part for part in paragraphs if not part.lstrip().startswith("#")]
    match = STATED_COUNT.search(body[0]) if body else None
    return int(match.group(1)) if match else None


def count_violations(files, lists):
    """Return the wrong counts of the version files and of the coverage README."""
    found = []
    for path, listed in sorted(lists.items(), key=lambda item: str(item[0])):
        stated = stated_count(files[path]) if path != EXEMPT else len(listed)
        if stated != len(listed):
            found.append(
                f"count: {path} states {stated} rules in its first paragraph; "
                f"it lists {len(listed)}"
            )
    rows = {}
    total = None
    for row in table_rows(files.get(COVERAGE_README, "")):
        link = LINK_TARGET.search(row[0])
        number = row[-1].strip("*")
        if link and number.isdigit():
            rows[link.group(1)] = int(number)
        elif row[0].strip("*") == "Total" and number.isdigit():
            total = int(number)
    for path, listed in sorted(lists.items(), key=lambda item: str(item[0])):
        if path.name not in rows:
            found.append(f"count: {COVERAGE_README} has no row for {path.name}")
        elif rows[path.name] != len(listed):
            found.append(
                f"count: {COVERAGE_README} states {rows[path.name]} rules for {path.name}; "
                f"it lists {len(listed)}"
            )
    listed_total = sum(len(listed) for listed in lists.values())
    if total != listed_total:
        found.append(
            f"count: {COVERAGE_README} states a total of {total} rules; "
            f"the files list {listed_total}"
        )
    return found


def rule_files(files):
    """Yield every file that defines rules, with its text outside code blocks."""
    for path, text in files.items():
        if path.parts[0] in build_index.SKIP_DIRS or path.name == "INDEX.md":
            continue
        yield path, FENCE.sub("", text)


def rule_starts(line):
    """Return the identifier and its position of every rule the line defines."""
    found = [(match.group(1), match.start(1)) for match in build_index.RULE.finditer(line)]
    row = build_index.RULE_ROW.match(line)
    if row:
        found.append((row.group(1), row.start(1)))
    return found


def rule_size_violations(files):
    """Return the rules longer than the limit, from their identifier to the end of their line."""
    found = []
    for path, text in rule_files(files):
        for line in text.splitlines():
            for rule, start in rule_starts(line):
                length = len(line) - start
                if length > RULE_CHARACTER_LIMIT:
                    found.append(
                        f"rule size: {path} {rule} has {length} characters; "
                        f"a rule has at most {RULE_CHARACTER_LIMIT} (CNV-2.4)"
                    )
    return found


def delivered_rules(lists, version, release):
    """Return the rules delivered by `version`: those of an earlier version, those of `version`
    itself at a release, and the exempt rules (CNV-2.5)."""
    delivered = set()
    for path, listed in lists.items():
        if path == EXEMPT:
            delivered.update(listed)
            continue
        listed_version = tuple(int(number) for number in path.stem.split("."))
        if listed_version < version or (release and listed_version == version):
            delivered.update(listed)
    return delivered


def rule_blocks(text):
    """Yield the rules each block of the text defines, with the block: a rule line and the
    indented lines under it."""
    lines = text.splitlines()
    for index, line in enumerate(lines):
        defined = [rule for rule, _ in rule_starts(line)]
        if not defined:
            continue
        block = [line]
        for following in lines[index + 1:]:
            if following and not following[0].isspace():
                break
            block.append(following)
        yield defined, "\n".join(block)


def mark_violations(files, lists, version, release):
    """Return the `[To verify]` marks in a delivered rule or in a table row of its file citing
    it."""
    delivered = delivered_rules(lists, version, release)
    found = []
    for path, text in rule_files(files):
        text = INLINE_CODE.sub("", text)
        owned = {rule for defined, _ in rule_blocks(text) for rule in defined} & delivered
        for defined, block in rule_blocks(text):
            if TO_VERIFY in block:
                found += [
                    f"mark to verify: {path} {rule} is delivered and holds '{TO_VERIFY}' (CNV-2.5)"
                    for rule in defined
                    if rule in delivered
                ]
        for line in text.splitlines():
            if not line.startswith("|") or TO_VERIFY not in line or rule_starts(line):
                continue
            cited = [rule for rule in dict.fromkeys(RULE_ID.findall(line)) if rule in owned]
            found += [
                f"mark to verify: {path} has '{TO_VERIFY}' in a table row of {rule}, "
                f"which is delivered (CNV-2.5)"
                for rule in cited
            ]
    return found


def violations(files, version=(0, 0, 0), release=False):
    """Return every violation of the structure of the specification, for the workspace version
    `version`, at a release when `release` is true."""
    rules, sections = definitions(files)
    lists = coverage_lists(files)
    return (
        size_violations(files)
        + template_violations(files)
        + reference_violations(files, rules, sections)
        + coverage_violations(lists, rules)
        + count_violations(files, lists)
        + rule_size_violations(files)
        + mark_violations(files, lists, version, release)
    )


def workspace_version():
    """Return the workspace version of `Cargo.toml` as three numbers (CFS-4.5)."""
    manifest = workspace.read_toml(pull_request.REPOSITORY_ROOT / "Cargo.toml")
    text = manifest["workspace"]["package"]["version"]
    return tuple(int(number) for number in text.split("."))


def main(arguments):
    """Entry point: print every violation and return 1 if there is any."""
    found = violations(load(), workspace_version(), "--release" in arguments)
    for message in found:
        print(message)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
