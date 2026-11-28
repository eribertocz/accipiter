"""Unit tests of the `issue-label` check (FLU-5.5, CIN-3.5)."""
import unittest

import check_issue_label


def violations(branch, labels, body="Closes #12"):
    """Run the check against an invented issue that carries the given labels."""

    def fetch(number):
        return {"number": number, "body": "", "labels": [{"name": name} for name in labels]}

    return check_issue_label.violations(branch, body, fetch)


class IssueLabelTests(unittest.TestCase):
    """Case 5 of development-workflow.md and case 11 of continuous-integration.md."""

    def flu_5_5_issue_with_neither_label_fails(self):
        """Case 5: an issue with neither `spec` nor `impl` fails."""
        self.assertEqual(
            violations("issue-12-core", ["spec-defect"]),
            ["FLU-5.5: issue #12 carries neither 'spec' nor 'impl'"],
        )

    def flu_5_5_issue_with_both_labels_fails(self):
        """Case 5: an issue with both labels fails."""
        self.assertEqual(
            violations("issue-12-core", ["spec", "impl"]),
            ["FLU-5.5: issue #12 carries both 'spec' and 'impl'"],
        )

    def flu_5_5_label_must_match_branch(self):
        """The label is `impl` for an `issue-` branch and `spec` for a `spec/` branch."""
        self.assertEqual(violations("issue-12-core", ["impl", "cross-module"]), [])
        self.assertEqual(violations("spec/topic", ["spec"]), [])
        self.assertEqual(
            violations("spec/topic", ["impl"]),
            ["FLU-5.5: issue #12 is labeled 'impl', but a spec/ branch needs 'spec'"],
        )
        self.assertEqual(
            violations("issue-12-core", ["spec"]),
            ["FLU-5.5: issue #12 is labeled 'spec', but an issue- branch needs 'impl'"],
        )

    def flu_5_5_invalid_branch_fails(self):
        """A branch of neither kind has no expected label and fails."""
        self.assertEqual(
            violations("feature/x", ["impl"]),
            ["FLU-3.3: branch 'feature/x' is neither issue-<number>-<short-name> nor spec/<topic>"],
        )

    def cin_3_5_description_without_issue_fails(self):
        """Case 11: an implementation pull request that names no issue fails."""
        self.assertEqual(
            violations("issue-12-core", ["impl"], body="No link."),
            ["CIN-3.5: the description names no issue with 'Closes #<number>'"],
        )

    def cin_3_5_specification_pull_request_without_issue_passes(self):
        """A `spec/` pull request that names no issue passes."""
        self.assertEqual(violations("spec/topic", [], body=""), [])


if __name__ == "__main__":
    unittest.main()
