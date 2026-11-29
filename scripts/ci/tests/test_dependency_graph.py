"""Unit tests of the `dependency-graph` check (ENG-2.1 to ENG-2.5)."""
import contextlib
import io
import unittest

import check_dependency_graph
import workspace
from fixtures import fixture


def messages(case):
    """Return the violations reported for one graph fixture."""
    return check_dependency_graph.violations(fixture("graph", case))


class DependencyGraphTests(unittest.TestCase):
    """The ENG-2 cases of `spec/architecture/components.md`."""

    def eng_2_1_cycle_fails(self):
        """Case 4: a cycle between two crates fails."""
        found = messages("cycle")
        self.assertTrue(any("dependency cycle" in message for message in found), found)

    def eng_2_1_real_workspace_passes(self):
        """The workspace of this repository follows the diagram."""
        self.assertEqual(check_dependency_graph.violations(workspace.REPOSITORY_ROOT), [])

    def eng_2_1_allowed_edges_pass(self):
        """Edges the diagram draws pass."""
        self.assertEqual(messages("allowed"), [])

    def eng_2_1_main_returns_failure(self):
        """The command exits with 1 on a violation."""
        root = str(fixture("graph", "cycle"))
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            code = check_dependency_graph.main(["--root", root])
        self.assertEqual(code, 1)
        self.assertIn("dependency cycle", output.getvalue())

    def eng_2_2_core_on_executor_fails(self):
        """Case 2: `accipiter-core` depending on `accipiter-executor-duckdb` fails."""
        self.assertEqual(
            messages("core-on-executor"),
            ["ENG-2.2: accipiter-core depends on accipiter-executor-duckdb; "
             "core depends only on contracts and ports"],
        )

    def eng_2_3_door_on_cache_fails(self):
        """Case 1: a door depending on `accipiter-cache` fails."""
        self.assertEqual(
            messages("door-on-cache"),
            ["ENG-2.3: accipiter-door-api depends on accipiter-cache; "
             "a door depends only on core and contracts"],
        )

    def eng_2_4_component_on_component_fails(self):
        """One component depending on another fails."""
        self.assertEqual(
            messages("component-on-component"),
            ["ENG-2.4: accipiter-jobs depends on accipiter-storage; "
             "components do not depend on each other"],
        )

    def eng_2_5_menura_outside_semantic_fails(self):
        """Case 3: a crate other than `accipiter-semantic` depending on `menura-core` fails."""
        self.assertEqual(
            messages("menura-outside-semantic"),
            ["ENG-2.5: accipiter-catalog depends on menura-core; only accipiter-semantic may"],
        )

    def eng_2_8_conformance_on_contracts_and_ports_passes(self):
        """The suite runner may depend on `accipiter-contracts` and `accipiter-ports`."""
        self.assertEqual(messages("allowed"), [])

    def eng_2_8_conformance_on_core_fails(self):
        """Any other edge from the suite runner fails."""
        self.assertEqual(
            messages("conformance-on-core"),
            ["ENG-2.1: accipiter-conformance depends on accipiter-core, "
             "an edge the ENG-2 diagram does not draw"],
        )


if __name__ == "__main__":
    unittest.main()
