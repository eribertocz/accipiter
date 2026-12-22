"""Unit tests of the fetch of the previous release for the coexistence test (TST-2.14), with
invented assets: nothing is downloaded."""
import contextlib
import hashlib
import io
import os
import pathlib
import tempfile
import unittest
from unittest import mock

import fetch_previous_release

PLATFORM = "linux-x86-64"
PROGRAM = fetch_previous_release.binary_name("accipiter", "0.3.1", PLATFORM)
WORKER = fetch_previous_release.binary_name("accipiter-worker", "0.3.1", PLATFORM)
INVENTED = {PROGRAM: b"invented program", WORKER: b"invented worker"}


def checksums(files):
    """Return the `SHA256SUMS` text of the invented `files`, as the release holds it."""
    return "".join(f"{hashlib.sha256(data).hexdigest()}  {name}\n" for name, data in files.items())


def assets(files, listed):
    """Return a fetch of the invented release: `files` and the `SHA256SUMS` of `listed`."""
    published = {**files, fetch_previous_release.CHECKSUMS: checksums(listed).encode("utf-8")}
    return lambda name: published[name]


def unreachable(name):
    """A fetch of a release that cannot be reached."""
    raise fetch_previous_release.Unreachable(f"v0.3.1 {name} failed: URLError")


class FetchPreviousReleaseTest(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.root = pathlib.Path(self.temporary.name)
        self.arguments = ["--root", str(self.root)]

    def tearDown(self):
        self.temporary.cleanup()

    def run_main(self, fetch_asset, environment):
        """Run the script on this platform; return its status and its output."""
        output = io.StringIO()
        platform = mock.patch.object(fetch_previous_release, "current_platform", return_value=PLATFORM)
        with platform, mock.patch.dict(os.environ, environment, clear=True):
            with contextlib.redirect_stdout(output):
                status = fetch_previous_release.main(self.arguments, fetch_asset)
        return status, output.getvalue()

    def tst_2_14_a_binary_that_matches_its_sum_is_installed_beside_the_other(self):
        status, output = self.run_main(assets(INVENTED, INVENTED), {})
        self.assertEqual((status, output), (0, ""))
        directory = fetch_previous_release.destination(self.root)
        self.assertEqual((directory / "accipiter").read_bytes(), b"invented program")
        self.assertEqual((directory / "accipiter-worker").read_bytes(), b"invented worker")
        self.assertTrue(os.access(directory / "accipiter", os.X_OK))

    def tst_2_14_a_binary_that_does_not_match_its_sum_fails_even_outside_ci(self):
        tampered = {**INVENTED, WORKER: b"another worker"}
        status, output = self.run_main(assets(tampered, INVENTED), {})
        self.assertEqual(status, 1)
        self.assertEqual(
            output,
            f"FAIL previous-release\nTST-2.14: the SHA-256 of {WORKER} does not match SHA256SUMS\n",
        )
        self.assertFalse(fetch_previous_release.destination(self.root).exists())

    def tst_2_14_a_binary_missing_from_the_sums_fails(self):
        status, output = self.run_main(assets(INVENTED, {PROGRAM: INVENTED[PROGRAM]}), {})
        self.assertEqual(status, 1)
        self.assertIn(f"{WORKER} is not listed in SHA256SUMS", output)
        self.assertFalse(fetch_previous_release.destination(self.root).exists())

    def tst_2_14_an_unreachable_release_skips_with_one_line_or_fails_in_ci(self):
        status, output = self.run_main(unreachable, {})
        self.assertEqual(status, 0)
        self.assertEqual(
            output, "skip previous-release (v0.3.1 SHA256SUMS failed: URLError)\n"
        )
        status, output = self.run_main(unreachable, {"CI": "true"})
        self.assertEqual(status, 1)
        self.assertTrue(output.startswith("FAIL previous-release\n"))
        self.assertFalse(fetch_previous_release.destination(self.root).exists())

    def tst_2_14_the_sums_are_read_in_the_format_of_sha256sum(self):
        digest = "a" * 64
        text = f"{digest}  {PROGRAM}\n{digest.upper()} *{WORKER}\nnot a line\n"
        self.assertEqual(
            fetch_previous_release.parse_checksums(text),
            {PROGRAM: digest, WORKER: digest},
        )


if __name__ == "__main__":
    unittest.main()
