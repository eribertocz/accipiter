"""Unit tests of the `spec-structure` check (CNV, the README of `spec/`)."""
import pathlib
import unittest

import check_spec_structure

README = """# Invented specification

## CNV-2 Rule identifiers

- **CNV-2.1.** Every rule has an identifier.
- **CNV-2.3.** Prefixes:

| Prefix | Subject | Prefix | Subject |
|---|---|---|---|
| CNV | Conventions | XMP | Example |
| ABC | Letters | | |

## Other
"""

RULES = """# Example rules

## Purpose

Invented rules. They cite CNV-2.1 and the section XMP-1.

## Depends on

Nothing. MG-REQ-0001 and QRY-2 belong to other modules.

## XMP-1 Example

- **XMP-1.1.** A rule.
- **XMP-1.2.** Another rule, after XMP-1.1.

## Test cases

| # | Case | Rule |
|---|---|---|
| 1 | A case | XMP-1.2 |

```toml
## a comment, not a section
```
"""

VERSION = """# Coverage scope of 0.1.0

The rules that enter version 0.1.0 (RDM-3.2): {count}. A rule enters one version.

| File | Rules |
|---|---|
| [`rules.md`](../rules.md) | {rules} |
"""

EXEMPT = """# Exempt

| Rules | Why exempt | Covered by |
|---|---|---|
| CNV-2.1, CNV-2.3 | Conventions | Check `spec-structure` (XMP-1.1) |
"""

COVERAGE_README = """# Coverage

| Version | Rules |
|---|---|
| [0.1.0](0.1.0.md) | {version} |
| [Exempt](exempt.md) | 2 |
| **Total** | **{total}** |
"""


def specification(**changes):
    """Return a valid invented specification, with some files replaced or added."""
    files = {
        "README.md": README,
        "01-vision.md": "# Vision\n\n## XMP-9 Not checked for its template\n",
        "rules.md": RULES,
        "coverage/0.1.0.md": VERSION.format(count=2, rules="XMP-1.1, XMP-1.2"),
        "coverage/exempt.md": EXEMPT,
        "coverage/README.md": COVERAGE_README.format(version=2, total=4),
        "decisions/0001-x.md": "# A decision\n\nIt cites XMP-7.7, which no longer exists.\n",
    }
    files.update(changes)
    return {pathlib.PurePosixPath(path): text for path, text in files.items() if text is not None}


def violations(**changes):
    """Run the check on an invented specification."""
    return check_spec_structure.violations(specification(**changes))


class SpecStructureTests(unittest.TestCase):
    """References, coverage, template and size of the specification files."""

    def cnv_2_1_valid_specification_passes(self):
        """The invented specification passes."""
        self.assertEqual(violations(), [])

    def cnv_2_1_reference_to_missing_rule_fails(self):
        """A reference to a rule that does not exist fails."""
        self.assertEqual(
            violations(**{"glossary.md": "# Glossary\n\nSee XMP-1.3, ABC-2 and XMP-1.1.\n"}),
            [
                "reference: glossary.md cites XMP-1.3, which does not exist",
                "reference: glossary.md cites ABC-2, which does not exist",
            ],
        )

    def cnv_2_1_rule_missing_from_coverage_fails(self):
        """A rule in no coverage file fails."""
        version = VERSION.format(count=1, rules="XMP-1.1")
        readme = COVERAGE_README.format(version=1, total=3)
        self.assertEqual(
            violations(**{"coverage/0.1.0.md": version, "coverage/README.md": readme}),
            ["coverage: XMP-1.2 is in no coverage file"],
        )

    def cnv_2_1_rule_in_two_coverage_files_fails(self):
        """A rule in two coverage files fails."""
        version = VERSION.format(count=3, rules="XMP-1.1, XMP-1.2, CNV-2.1")
        readme = COVERAGE_README.format(version=3, total=5)
        self.assertEqual(
            violations(**{"coverage/0.1.0.md": version, "coverage/README.md": readme}),
            ["coverage: CNV-2.1 is in coverage/0.1.0.md and coverage/exempt.md"],
        )

    def cnv_2_1_coverage_entry_that_is_not_a_rule_fails(self):
        """A coverage entry that names a section, not a rule, fails."""
        version = VERSION.format(count=3, rules="XMP-1.1, XMP-1.2, XMP-1")
        readme = COVERAGE_README.format(version=3, total=5)
        self.assertEqual(
            violations(**{"coverage/0.1.0.md": version, "coverage/README.md": readme}),
            ["coverage: coverage/0.1.0.md lists XMP-1, which is not a rule"],
        )

    def cnv_2_1_wrong_counts_fail(self):
        """Wrong counts in the coverage README and in a version file fail."""
        version = VERSION.format(count=3, rules="XMP-1.1, XMP-1.2")
        readme = COVERAGE_README.format(version=1, total=9)
        self.assertEqual(
            violations(**{"coverage/0.1.0.md": version, "coverage/README.md": readme}),
            [
                "count: coverage/0.1.0.md states 3 rules in its first paragraph; it lists 2",
                "count: coverage/README.md states 1 rules for 0.1.0.md; it lists 2",
                "count: coverage/README.md states a total of 9 rules; the files list 4",
            ],
        )

    def cnv_2_1_coverage_file_without_row_fails(self):
        """A version file without a row in the coverage README fails."""
        version = VERSION.format(count=0, rules="")
        self.assertIn(
            "count: coverage/README.md has no row for 0.2.0.md",
            violations(**{"coverage/0.2.0.md": version}),
        )

    def cnv_2_1_file_of_501_lines_fails(self):
        """A 501-line specification file fails; a 500-line file passes."""
        self.assertEqual(violations(**{"notes.md": "line\n" * 500}), [])
        self.assertEqual(
            violations(**{"notes.md": "line\n" * 501}),
            ["size: notes.md has 501 lines; no specification file exceeds 500"],
        )

    def cnv_2_1_purpose_and_depends_on_come_first(self):
        """`## Purpose` is the first section and `## Depends on` the second."""
        swapped = RULES.replace("## Purpose", "## Swap").replace("## Depends on", "## Purpose")
        swapped = swapped.replace("## Swap", "## Depends on")
        self.assertEqual(
            violations(**{"rules.md": swapped}),
            ["template: rules.md starts with 'Depends on', 'Purpose'; "
             "it must start with 'Purpose', 'Depends on'"],
        )

    def cnv_2_1_open_verification_is_last(self):
        """An `## Open verification` section is the last one."""
        text = RULES.replace("## Test cases", "## Open verification\n\nNone.\n\n## Test cases")
        self.assertEqual(
            violations(**{"rules.md": text}),
            ["template: rules.md has 'Open verification' before 'Test cases'; it must be last"],
        )
        self.assertEqual(violations(**{"rules.md": RULES + "\n## Open verification\n"}), [])


if __name__ == "__main__":
    unittest.main()
