"""Unit tests of the `scope` check (FLU-3.3, FLU-5.3, CIN-3.5, CIN-3.6)."""
import unittest

import check_scope
import pull_request

SCOPE = ("spec/", "AGENTS.md", ".claude/", ".github/ISSUE_TEMPLATE/")
ISSUE_BODY = "## Read\n\n- `spec/a.md`\n\n## Files\n\n- `crates/accipiter-core/`\n- `justfile`\n"


def fetch(number):
    """Return an invented issue, whatever its number."""
    return {"number": number, "body": ISSUE_BODY, "labels": [{"name": "impl"}]}


def violations(branch, changed, body="Closes #12"):
    """Run the check on invented inputs."""
    return check_scope.violations(branch, body, changed, SCOPE, fetch)


class ScopeTests(unittest.TestCase):
    """Cases 1 to 3 of development-workflow.md; cases 2, 10 and 11 of continuous-integration.md."""

    def flu_3_3_branch_feature_x_fails(self):
        """Case 1: a branch named `feature/x` fails."""
        self.assertEqual(
            violations("feature/x", ["justfile"]),
            ["FLU-3.3: branch 'feature/x' is neither issue-<number>-<short-name> nor spec/<topic>"],
        )

    def flu_3_3_valid_branch_names_pass(self):
        """Both allowed forms pass, and only those."""
        self.assertEqual(violations("issue-12-core", ["justfile"]), [])
        self.assertEqual(violations("spec/topic-1", ["spec/a.md"]), [])
        self.assertNotEqual(violations("issue-12", ["justfile"]), [])
        self.assertNotEqual(violations("spec/Topic", ["spec/a.md"]), [])

    def flu_5_3_issue_branch_changing_spec_fails(self):
        """Case 2: an `issue-` branch that changes `spec/` fails."""
        self.assertEqual(
            violations("issue-12-core", ["spec/a.md"]),
            [
                "FLU-5.3: spec/a.md is in the specification scope; "
                "an issue- branch may not change it",
                "CIN-3.6: spec/a.md is not listed under Files of issue #12",
            ],
        )

    def flu_5_3_spec_branch_changing_code_fails(self):
        """Case 3: a `spec/` branch that changes code fails."""
        self.assertEqual(
            violations("spec/topic", ["spec/a.md", "crates/accipiter-core/src/lib.rs"], body=""),
            [
                "FLU-5.3: crates/accipiter-core/src/lib.rs is outside the specification scope; "
                "a spec/ branch may not change it"
            ],
        )

    def flu_5_3_scope_file_entries(self):
        """An entry ending with `/` covers a directory; any other entry covers one file."""
        self.assertTrue(pull_request.covered("spec/deep/b.md", SCOPE))
        self.assertTrue(pull_request.covered("AGENTS.md", SCOPE))
        self.assertFalse(pull_request.covered("AGENTS.md.bak", SCOPE))
        self.assertFalse(pull_request.covered("specification.md", SCOPE))

    def flu_5_3_scope_file_format(self):
        """Blank lines and comment lines of the scope file are ignored."""
        text = "# header\n\nspec/\n  AGENTS.md  \n# spec-like/\n"
        self.assertEqual(pull_request.parse_scope(text), ("spec/", "AGENTS.md"))

    def cin_3_5_description_without_issue_fails(self):
        """Case 11: an implementation pull request that names no issue fails."""
        self.assertEqual(
            violations("issue-12-core", ["justfile"], body="Closes #"),
            ["CIN-3.5: the description names no issue with 'Closes #<number>'"],
        )

    def cin_3_5_description_with_two_issues_fails(self):
        """A description that names two issues fails, on either kind of branch."""
        expected = ["CIN-3.5: the description names more than one issue: #12, #13"]
        body = "Closes #12\nCloses #13"
        self.assertEqual(violations("issue-12-core", ["justfile"], body), expected)
        self.assertEqual(violations("spec/topic", ["spec/a.md"], body), expected)

    def cin_3_5_specification_pull_request_without_issue_passes(self):
        """A specification pull request may name no issue."""
        self.assertEqual(violations("spec/topic", ["spec/a.md"], body=""), [])

    def cin_3_6_file_not_listed_fails(self):
        """Case 10: a changed file that the issue does not list fails."""
        self.assertEqual(
            violations("issue-12-core", ["justfile", "crates/accipiter-cache/src/lib.rs"]),
            ["CIN-3.6: crates/accipiter-cache/src/lib.rs is not listed under Files of issue #12"],
        )

    def cin_3_6_workflow_not_listed_fails(self):
        """Case 2: a changed workflow that the issue does not list fails."""
        self.assertEqual(
            violations("issue-12-core", [".github/workflows/ci.yml"]),
            ["CIN-3.6: .github/workflows/ci.yml is not listed under Files of issue #12"],
        )

    def cin_3_6_directory_entry_covers_everything_below(self):
        """An entry ending with `/` covers every path below it; only the Files section counts."""
        self.assertEqual(violations("issue-12-core", ["crates/accipiter-core/src/a/b.rs"]), [])
        self.assertEqual(
            pull_request.issue_files(ISSUE_BODY), ("crates/accipiter-core/", "justfile")
        )


if __name__ == "__main__":
    unittest.main()
