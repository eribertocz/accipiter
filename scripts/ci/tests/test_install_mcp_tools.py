"""Tests of the installation of the packages of `mcp-conformance` (CIN-1.14)."""
import json
import pathlib
import tempfile
import unittest
from unittest import mock

import install_mcp_tools as tools

INTEGRITY = "sha512-" + "A" * 86 + "=="


def lock(**changes):
    """Return a lock file of one package, whose entry has `changes`."""
    package = {"resolved": tools.REGISTRY + "zod/-/zod-4.0.0.tgz", "integrity": INTEGRITY}
    return {"packages": {"": {"name": "checks"}, "node_modules/zod": package | changes}}


class InstallMcpToolsTests(unittest.TestCase):
    """A package is installed only as its lock file pins it."""

    def installed(self, content, node="v22.1.0"):
        """Install with the lock file `content`; return the commands that were run."""
        commands = []

        def run(command, _directory):
            commands.append([pathlib.Path(command[0]).stem, *command[1:]])
            return node

        with tempfile.TemporaryDirectory() as folder:
            source = pathlib.Path(folder, "source")
            source.mkdir()
            (source / tools.LOCK).write_text(json.dumps(content), encoding="utf-8")
            with mock.patch.object(tools, "run", run):
                tools.install(source, pathlib.Path(folder, "destination"))
        return commands

    def cin_1_14_the_lock_file_of_the_repository_pins_every_package(self):
        content = json.loads((tools.SOURCE / tools.LOCK).read_text(encoding="utf-8"))
        self.assertGreater(len(content["packages"]), 2)
        self.assertEqual(tools.unpinned(content), [])

    def cin_1_14_a_package_without_its_hash_or_of_another_place_is_refused(self):
        for changes in (
            {"integrity": ""},
            {"integrity": "sha1-" + "A" * 27 + "="},
            {"resolved": "https://packages.example/zod.tgz"},
        ):
            with self.subTest(changes), self.assertRaisesRegex(tools.ToolsError, "CIN-1.14.*zod"):
                self.installed(lock(**changes))

    def cin_1_14_no_script_of_a_package_runs(self):
        self.assertIn("--ignore-scripts", self.installed(lock())[-1])
        self.assertEqual(self.installed(lock())[-1][:2], ["npm", "ci"])

    def tst_3_3_an_older_node_is_refused(self):
        with self.assertRaisesRegex(tools.ToolsError, "older than 22"):
            self.installed(lock(), node="v20.11.0")


if __name__ == "__main__":
    unittest.main()
