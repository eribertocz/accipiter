"""The list of specification files that code reads covers every such file (CIN-1.6, case 16 of
continuous-integration.md).

Code is every file under `crates/`, `scripts/ci/` (its test fixtures aside, which are invented
data) and `.github/workflows/`. A file names a path under `spec/` when its code holds the text
`spec/<path>` and that path exists in the repository; comments, Python docstrings and the bare
`spec/` of branch names and of the specification scope are not names. Each named path must be
covered by `.github/code-reads-spec.txt`, so that a pull request that changes it runs the checks
that read it.
"""
import ast
import io
import pathlib
import re
import tokenize
import unittest

import changes
import pull_request
from fixtures import fixture

CODE_DIRECTORIES = ("crates", "scripts/ci", ".github/workflows")
FIXTURE_DIRECTORY = ("scripts", "ci", "tests", "fixtures")
SPECIFICATION = "spec"
NAME = re.compile(r"(?<![A-Za-z0-9_.-])spec/[A-Za-z0-9_./-]*")
PYTHON_TEXT_TOKENS = {tokenize.STRING, getattr(tokenize, "FSTRING_MIDDLE", tokenize.STRING)}
LINE_COMMENTS = {".rs": "//", ".yml": "#", ".yaml": "#", ".toml": "#", ".sh": "#"}


def docstring_lines(text):
    """Return the line numbers of the docstrings of a Python module, its classes and functions."""
    lines = set()
    for node in ast.walk(ast.parse(text)):
        body = getattr(node, "body", None)
        if not isinstance(body, list) or not body or not isinstance(body[0], ast.Expr):
            continue
        value = body[0].value
        if isinstance(value, ast.Constant) and isinstance(value.value, str):
            lines.update(range(body[0].lineno, body[0].end_lineno + 1))
    return lines


def python_code(text):
    """Return the string literals of a Python file, without its comments and docstrings."""
    skipped = docstring_lines(text)
    tokens = tokenize.generate_tokens(io.StringIO(text).readline)
    return [
        token.string
        for token in tokens
        if token.type in PYTHON_TEXT_TOKENS and token.start[0] not in skipped
    ]


def other_code(text, comment):
    """Return the lines of a file without its comments, for a line-comment marker."""
    code = []
    for line in text.splitlines():
        if line.lstrip().startswith(comment):
            continue
        code.append(line.split(f" {comment}", 1)[0] if comment == "#" else line)
    return code


def code_texts(path):
    """Return the pieces of code of one file that may name a path, or nothing for other files."""
    text = path.read_text(encoding="utf-8", errors="replace")
    if path.suffix == ".py":
        return python_code(text)
    comment = LINE_COMMENTS.get(path.suffix)
    return other_code(text, comment) if comment else []


def named_paths(root, texts):
    """Return the existing paths under `spec/` that some text names, directories ending in `/`."""
    names = set()
    for text in texts:
        for match in NAME.findall(text):
            target = root / match.rstrip("./")
            if target == root / SPECIFICATION or not target.exists():
                continue
            relative = target.relative_to(root).as_posix()
            names.add(f"{relative}/" if target.is_dir() else relative)
    return names


def code_files(root):
    """Return the code files of one repository, its test fixtures aside, sorted."""
    fixtures = root.joinpath(*FIXTURE_DIRECTORY)
    files = []
    for directory in CODE_DIRECTORIES:
        for path in sorted((root / directory).rglob("*")):
            if path.is_file() and fixtures not in path.parents:
                files.append(path)
    return files


def uncovered(root, entries):
    """Return one message per code file and named path that the list does not cover."""
    messages = []
    for path in code_files(root):
        for name in sorted(named_paths(root, code_texts(path))):
            if not pull_request.covered(name, entries):
                messages.append(
                    f"CIN-1.6: {path.relative_to(root).as_posix()} reads {name}, "
                    "which .github/code-reads-spec.txt does not cover"
                )
    return messages


class CodeReadsSpecificationTests(unittest.TestCase):
    """Every file under `spec/` that code names is in `.github/code-reads-spec.txt`."""

    def cin_1_6_uncovered_read_fails_naming_the_path(self):
        """Case 16: code naming a file the list does not cover fails, naming file and path."""
        self.assertEqual(
            uncovered(fixture("code-reads"), ("spec/reference/listed.md", "spec/contracts/")),
            [
                "CIN-1.6: crates/accipiter-core/src/lib.rs reads spec/behavior/hidden.md, "
                "which .github/code-reads-spec.txt does not cover",
                "CIN-1.6: .github/workflows/build.yml reads spec/behavior/hidden.md, "
                "which .github/code-reads-spec.txt does not cover",
            ],
        )

    def cin_1_6_covered_reads_pass(self):
        """Comments, docstrings, branch names and listed paths are not reported."""
        entries = ("spec/reference/listed.md", "spec/contracts/", "spec/behavior/hidden.md")
        self.assertEqual(uncovered(fixture("code-reads"), entries), [])

    def cin_1_6_list_covers_every_read_of_this_repository(self):
        """Every path under `spec/` that the code of this repository names is listed."""
        root = pull_request.REPOSITORY_ROOT
        self.assertTrue(code_files(root))
        self.assertEqual(uncovered(root, changes.entries(changes.read_code_reads())), [])


if __name__ == "__main__":
    unittest.main()
