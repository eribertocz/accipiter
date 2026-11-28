"""Unit tests of the workflow pin check (CIN-1.3, continuous-integration.md case 3)."""
import unittest

import check_workflows
import workspace
from fixtures import fixture


class WorkflowPinTests(unittest.TestCase):
    """Every action of every workflow is pinned by a full commit hash."""

    def cin_1_3_action_pinned_by_tag_fails(self):
        """An action referenced by tag instead of hash fails."""
        self.assertEqual(
            check_workflows.violations(fixture("workflows", "tag")),
            ["CIN-1.3: build.yml:9 uses actions/checkout@v7, not pinned by a full commit hash"],
        )

    def cin_1_3_action_pinned_by_short_hash_fails(self):
        """An action referenced by an abbreviated hash fails."""
        self.assertEqual(
            check_workflows.violations(fixture("workflows", "short-hash")),
            ["CIN-1.3: build.yml:9 uses actions/checkout@3d3c42e, not pinned by a full commit hash"],
        )

    def cin_1_3_action_pinned_by_full_hash_passes(self):
        """Actions referenced by a full 40-character hash pass, quoted or not."""
        self.assertEqual(check_workflows.violations(fixture("workflows", "full-hash")), [])

    def cin_1_3_real_workflows_pass(self):
        """Every workflow of this repository pins its actions by full hash."""
        workflows = workspace.REPOSITORY_ROOT / ".github" / "workflows"
        self.assertTrue(check_workflows.workflow_files(workflows))
        self.assertEqual(check_workflows.violations(workflows), [])


if __name__ == "__main__":
    unittest.main()
