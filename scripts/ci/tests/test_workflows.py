"""Unit tests of the workflow checks: pins (CIN-1.3, continuous-integration.md case 3) and no
cached build directory (CIN-1.2)."""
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
        self.assertEqual(check_workflows.unpinned_actions(workflows), [])


class BuildDirectoryCacheTests(unittest.TestCase):
    """No cache step of any workflow keeps the build directory `target`."""

    def cin_1_2_cached_target_fails(self):
        """A cache step whose paths include `target`, in a block or inline, fails."""
        self.assertEqual(
            check_workflows.violations(fixture("workflows", "cached-target")),
            [
                "CIN-1.2: build.yml:14 caches the build directory target, "
                "whose stale artifacts cargo can take as fresh",
                "CIN-1.2: build.yml:19 caches the build directory "
                "${{ github.workspace }}/target/debug, "
                "whose stale artifacts cargo can take as fresh",
            ],
        )

    def cin_1_2_cached_registry_passes(self):
        """Caching only the cargo registry and git databases passes; other actions are ignored."""
        self.assertEqual(check_workflows.violations(fixture("workflows", "cached-registry")), [])

    def cin_1_2_real_workflows_cache_no_target(self):
        """No workflow of this repository caches the build directory."""
        workflows = workspace.REPOSITORY_ROOT / ".github" / "workflows"
        self.assertEqual(check_workflows.cached_build_directories(workflows), [])


if __name__ == "__main__":
    unittest.main()
