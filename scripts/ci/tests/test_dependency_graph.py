"""Unit tests of the `dependency-graph` check (ENG-2.1 to ENG-2.5)."""
import contextlib
import io
import pathlib
import tempfile
import unittest

import check_dependency_graph
import workspace
from fixtures import fixture


def messages(case):
    """Return the violations reported for one graph fixture."""
    return check_dependency_graph.violations(fixture("graph", case))


WINDOWS = "[target.'cfg(windows)'.dependencies]"


def graph_messages(manifests):
    """Return the violations of an invented workspace.

    `manifests` maps a crate name to the lines of its manifest after `[package]`.
    """
    with tempfile.TemporaryDirectory() as directory:
        root = pathlib.Path(directory)
        (root / "Cargo.toml").write_text(
            '[workspace]\nresolver = "3"\nmembers = ["crates/*"]\n', encoding="utf-8"
        )
        for name, lines in manifests.items():
            crate = root / "crates" / name
            (crate / "src").mkdir(parents=True)
            (crate / "src" / "lib.rs").write_text("", encoding="utf-8")
            text = "\n".join(
                ["[package]", f'name = "{name}"', 'version = "0.1.0"', 'edition = "2024"', *lines]
            )
            (crate / "Cargo.toml").write_text(text + "\n", encoding="utf-8")
        return check_dependency_graph.violations(root)


def dependency(name):
    """The manifest line of a path dependency on another invented crate."""
    return f'{name} = {{ path = "../{name}" }}'


BASE = {
    "accipiter-contracts": [],
    "accipiter-ports": ["[dependencies]", dependency("accipiter-contracts")],
    "accipiter-windows-acl": [],
}
STORAGE_ON_WINDOWS = [
    "[dependencies]",
    dependency("accipiter-contracts"),
    dependency("accipiter-ports"),
    WINDOWS,
    dependency("accipiter-windows-acl"),
]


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

    def eng_2_1_crate_outside_the_table_fails(self):
        """A crate the table does not list, such as a crate of the diagram whose version has not
        come yet, fails until its version adds it with its edges (F-31)."""
        self.assertEqual(
            graph_messages({**BASE, "accipiter-jobs": []}),
            ["ENG-2.1: accipiter-jobs is not a crate of the ENG-2 table"],
        )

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

    def eng_2_3_door_on_component_fails(self):
        """Case 1: a door depending on a component, such as the cache, fails."""
        self.assertEqual(
            messages("door-on-component"),
            ["ENG-2.3: accipiter-door-api depends on accipiter-limits; "
             "a door depends only on core and contracts, "
             "and the API and MCP doors also on http and functions"],
        )
        cache = ["[dependencies]", dependency("accipiter-ports")]
        door = ["[dependencies]", dependency("accipiter-cache")]
        self.assertEqual(
            graph_messages({**BASE, "accipiter-cache": cache, "accipiter-door-api": door}),
            ["ENG-2.3: accipiter-door-api depends on accipiter-cache; "
             "a door depends only on core and contracts, "
             "and the API and MCP doors also on http and functions"],
        )

    def eng_2_3_the_doors_on_what_they_share_pass(self):
        """`core <- { http, functions } <- { door-api, door-mcp }` is drawn by the diagram."""
        core = ["[dependencies]", dependency("accipiter-ports")]
        shared = ["[dependencies]", dependency("accipiter-contracts"), dependency("accipiter-core")]
        door = [*shared, dependency("accipiter-functions"), dependency("accipiter-http")]
        crates = {
            **BASE, "accipiter-core": core, "accipiter-functions": shared,
            "accipiter-http": shared, "accipiter-door-api": door, "accipiter-door-mcp": door,
        }
        self.assertEqual(graph_messages(crates), [])

    def eng_2_3_one_door_on_the_other_fails(self):
        """The doors do not depend on each other."""
        for source, target in (
            ("accipiter-door-mcp", "accipiter-door-api"),
            ("accipiter-door-api", "accipiter-door-mcp"),
        ):
            with self.subTest(source=source):
                crates = {**BASE, target: [], source: ["[dependencies]", dependency(target)]}
                self.assertEqual(
                    graph_messages(crates),
                    [f"ENG-2.3: {source} depends on {target}; "
                     "a door depends only on core and contracts, "
                     "and the API and MCP doors also on http and functions"],
                )

    def eng_2_3_what_the_doors_share_depends_only_on_core_and_contracts(self):
        """Neither shared crate depends on the other, on a component, on `ports` or on a door."""
        for source, target in (
            ("accipiter-http", "accipiter-functions"),
            ("accipiter-functions", "accipiter-http"),
            ("accipiter-http", "accipiter-cache"),
            ("accipiter-functions", "accipiter-ports"),
            ("accipiter-functions", "accipiter-door-api"),
        ):
            with self.subTest(source=source, target=target):
                crates = {**BASE, target: [], source: ["[dependencies]", dependency(target)]}
                if target in BASE:
                    crates[target] = BASE[target]
                self.assertEqual(
                    graph_messages(crates),
                    [f"ENG-2.3: {source} depends on {target}; "
                     "it depends only on core and contracts"],
                )

    def eng_2_4_cache_on_ports_passes_and_on_another_component_fails(self):
        """The cache is a component: it depends on contracts and ports only, and never on the
        storage it will read."""
        ports = ["[dependencies]", dependency("accipiter-ports")]
        self.assertEqual(graph_messages({**BASE, "accipiter-cache": ports}), [])
        storage = ["[dependencies]", dependency("accipiter-storage")]
        self.assertEqual(
            graph_messages({**BASE, "accipiter-storage": ports, "accipiter-cache": storage}),
            ["ENG-2.4: accipiter-cache depends on accipiter-storage; "
             "components do not depend on each other"],
        )

    def eng_2_4_component_on_component_fails(self):
        """One component depending on another fails."""
        self.assertEqual(
            messages("component-on-component"),
            ["ENG-2.4: accipiter-limits depends on accipiter-storage; "
             "components do not depend on each other"],
        )

    def eng_2_4_storage_on_windows_acl_on_windows_passes(self):
        """`windows-acl <- storage` on Windows targets is drawn by the diagram."""
        self.assertEqual(graph_messages({**BASE, "accipiter-storage": STORAGE_ON_WINDOWS}), [])

    def eng_2_4_storage_on_windows_acl_on_every_target_fails(self):
        """The edge outside the Windows targets fails."""
        storage = ["[dependencies]", dependency("accipiter-contracts"),
                   dependency("accipiter-windows-acl")]
        self.assertEqual(
            graph_messages({**BASE, "accipiter-storage": storage}),
            ["ENG-2: accipiter-storage depends on accipiter-windows-acl "
             "outside the Windows targets"],
        )

    def eng_2_4_storage_on_windows_acl_on_another_target_fails(self):
        """The edge under a target other than `cfg(windows)` fails."""
        storage = ["[target.'cfg(unix)'.dependencies]", dependency("accipiter-windows-acl")]
        self.assertEqual(
            graph_messages({**BASE, "accipiter-storage": storage}),
            ["ENG-2: accipiter-storage depends on accipiter-windows-acl "
             "outside the Windows targets"],
        )

    def eng_2_4_other_crate_on_windows_acl_fails(self):
        """Only `accipiter-storage` depends on `accipiter-windows-acl`."""
        found = graph_messages({
            **BASE,
            "accipiter-limits": [WINDOWS, dependency("accipiter-windows-acl")],
            "accipiter-program": [WINDOWS, dependency("accipiter-windows-acl")],
        })
        self.assertEqual(found, [
            "ENG-2.4: accipiter-limits depends on accipiter-windows-acl; "
            "only accipiter-storage may",
            "ENG-2.4: accipiter-program depends on accipiter-windows-acl; "
            "only accipiter-storage may",
        ])

    def eng_2_4_windows_acl_on_a_workspace_crate_fails(self):
        """`accipiter-windows-acl` depends on no crate of the workspace."""
        found = graph_messages({
            **BASE,
            "accipiter-windows-acl": ["[dependencies]", dependency("accipiter-contracts")],
        })
        self.assertEqual(found, [
            "ENG-2.4: accipiter-windows-acl depends on accipiter-contracts; "
            "it depends on no crate of the workspace",
        ])

    def eng_2_5_menura_outside_semantic_fails(self):
        """Case 3: a crate other than `accipiter-semantic` depending on `menura-core` fails."""
        self.assertEqual(
            messages("menura-outside-semantic"),
            ["ENG-2.5: accipiter-limits depends on menura-core; only accipiter-semantic may"],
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

    def eng_2_8_the_benchmarks_depend_on_libraries_and_no_crate_depends_on_them(self):
        """The measurements may use any shipped library, and none uses them."""
        crates = {**BASE, "accipiter-semantic": []}
        crates["accipiter-benchmarks"] = [
            "[dependencies]", dependency("accipiter-ports"), dependency("accipiter-semantic"),
        ]
        self.assertEqual(graph_messages(crates), [])
        crates["accipiter-benchmarks"] = []
        crates["accipiter-semantic"] = ["[dependencies]", dependency("accipiter-benchmarks")]
        self.assertEqual(
            graph_messages(crates),
            ["ENG-2.1: accipiter-semantic depends on accipiter-benchmarks, "
             "an edge the ENG-2 diagram does not draw"],
        )


if __name__ == "__main__":
    unittest.main()
