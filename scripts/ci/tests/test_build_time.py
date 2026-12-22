"""Unit tests of what keeps the build of the CI jobs short (CIN-1.7, CIN-1.8)."""
import re
import unittest

import workspace


class BuildTimeTest(unittest.TestCase):
    """The settings without which cargo compiles DuckDB more than once in one job."""

    def test_cin_1_8_build_scripts_have_one_profile_in_every_command(self):
        profile = workspace.read_toml(workspace.REPOSITORY_ROOT / "Cargo.toml")["profile"]["dev"]
        self.assertIs(profile["build-override"]["debug"], False)
        self.assertEqual(profile["build-override"]["strip"], "none")

    def test_cin_1_8_object_storage_compiles_one_selection_of_packages(self):
        justfile = (workspace.REPOSITORY_ROOT / "justfile").read_text(encoding="utf-8")
        line = next(line for line in justfile.splitlines() if "{{run}} object-storage " in line)
        commands = re.findall(r'"(cargo [^"]*)"', line)
        self.assertTrue(commands)
        for command in commands:
            self.assertIn("--locked $packages", command)

    def test_cin_1_8_a_failed_build_never_writes_the_dependency_cache(self):
        workflow = workspace.REPOSITORY_ROOT / ".github" / "workflows" / "ci.yml"
        text = workflow.read_text(encoding="utf-8")
        self.assertNotRegex(text, r"(?m)^\s*cache-on-failure\s*:")
        platforms = text[text.index("\n  platforms:\n") : text.index("\n  identity-providers:\n")]
        build = platforms.index("run: cargo build --locked")
        self.assertGreater(platforms.index("CACHE_ON_FAILURE=true"), build)


if __name__ == "__main__":
    unittest.main()
