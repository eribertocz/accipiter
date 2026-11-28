"""Unit tests of the approved list and the pinning of dependencies (TEC-2.1, OPS-6.1, OPS-6.3)."""
import unittest

import check_approved_dependencies
import workspace
from fixtures import fixture

UNAPPROVED = "TEC-2.1: accipiter-contracts depends on serde, which is not approved in deny.toml"


def messages(case):
    """Return the violations reported for one dependency fixture."""
    return check_approved_dependencies.violations(fixture("dependencies", case))


class ApprovedDependencyTests(unittest.TestCase):
    """Cases 3 and 10 of `spec/engineering/technology.md`."""

    def tec_2_1_unapproved_dependency_fails(self):
        """Case 3: a direct dependency missing from the approved list fails."""
        self.assertEqual(messages("unapproved"), [UNAPPROVED])

    def tec_2_1_unapproved_workspace_dependency_fails(self):
        """Case 10: a dependency inherited from the workspace table is checked too."""
        self.assertEqual(messages("unapproved-through-workspace"), [UNAPPROVED])

    def tec_2_1_unapproved_dev_dependency_fails(self):
        """A development dependency is a direct dependency."""
        self.assertEqual(
            messages("unapproved-dev-dependency"),
            ["TEC-2.1: accipiter-ports depends on proptest, which is not approved in deny.toml"],
        )

    def tec_2_1_approved_dependency_passes(self):
        """A dependency on the approved list passes."""
        self.assertEqual(messages("approved"), [])

    def tec_2_1_workspace_crates_need_no_approval(self):
        """Dependencies between workspace crates are not on the list."""
        self.assertEqual(messages("workspace-only"), [])

    def tec_2_1_missing_list_fails(self):
        """A `deny.toml` without the approved list fails."""
        self.assertEqual(len(messages("no-markers")), 1)

    def tec_2_1_real_workspace_passes(self):
        """This repository declares no unapproved dependency."""
        self.assertEqual(check_approved_dependencies.violations(workspace.REPOSITORY_ROOT), [])

    def ops_6_3_unpinned_version_fails(self):
        """A version requirement that is not `=x.y.z` fails."""
        self.assertEqual(
            messages("unpinned"),
            ['OPS-6.3: accipiter-contracts requires serde = "1.0"; versions are pinned as =x.y.z'],
        )


if __name__ == "__main__":
    unittest.main()
