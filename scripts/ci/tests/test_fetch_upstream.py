"""Unit tests of the fetch of the upstream test data (TST-3.5), against an invented local
repository."""
import contextlib
import io
import os
import pathlib
import subprocess
import tempfile
import unittest
from unittest import mock

import fetch_upstream


def git(directory, *arguments):
    """Run git in `directory` and return its standard output."""
    return subprocess.run(
        ["git", "-C", str(directory), *arguments],
        check=True,
        stdout=subprocess.PIPE,
        text=True,
    ).stdout.strip()


def invented_repository(root):
    """Create a repository with one commit under `root`; return its path and its commit."""
    source = root / "source"
    source.mkdir()
    git(source, "init", "--quiet")
    (source / "example.json").write_text("{}\n", encoding="utf-8")
    git(source, "add", "example.json")
    git(
        source,
        "-c", "user.name=Invented",
        "-c", "user.email=invented@example.com",
        "commit", "--quiet", "-m", "invented",
    )
    git(source, "config", "uploadpack.allowReachableSHA1InWant", "true")
    return source, git(source, "rev-parse", "HEAD")


class FetchUpstreamTest(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.root = pathlib.Path(self.temporary.name)

    def tearDown(self):
        self.temporary.cleanup()

    def tst_3_5_the_pinned_commit_is_fetched_and_verified(self):
        source, commit = invented_repository(self.root)
        target = fetch_upstream.destination(self.root, "invented", commit)
        self.assertIsNone(fetch_upstream.fetch(target, source.as_uri(), commit))
        self.assertEqual(fetch_upstream.fetched_commit(target), commit)
        self.assertTrue((target / "example.json").is_file())
        self.assertIsNone(fetch_upstream.fetch(target, source.as_uri(), commit))

    def tst_3_5_a_commit_that_cannot_be_fetched_fails(self):
        source, _ = invented_repository(self.root)
        absent = "0" * 40
        target = fetch_upstream.destination(self.root, "invented", absent)
        message = fetch_upstream.fetch(target, source.as_uri(), absent)
        self.assertIn("failed", message)

    def tst_3_5_mergus_is_pinned_at_the_commit_of_release_v0_7_0(self):
        url, commit = fetch_upstream.PROJECTS["mergus"]
        self.assertEqual(url, "https://github.com/eribertocz/mergus")
        self.assertEqual(commit, "c0279481571c0c95d87bc5159cd49ab878b48c78")

    def tst_3_5_without_the_data_ci_fails_and_elsewhere_skips(self):
        failing = {"invented": ("file:///nowhere/at/all", "0" * 40)}
        arguments = ["--root", str(self.root)]
        with mock.patch.object(fetch_upstream, "PROJECTS", failing):
            with mock.patch.dict(os.environ, {"CI": "true"}):
                with contextlib.redirect_stdout(io.StringIO()):
                    self.assertEqual(fetch_upstream.main(arguments), 1)
            without_ci = {name: value for name, value in os.environ.items() if name != "CI"}
            output = io.StringIO()
            with mock.patch.dict(os.environ, without_ci, clear=True):
                with contextlib.redirect_stdout(output):
                    self.assertEqual(fetch_upstream.main(arguments), 0)
            self.assertTrue(output.getvalue().startswith("skip upstream ("))


if __name__ == "__main__":
    unittest.main()
