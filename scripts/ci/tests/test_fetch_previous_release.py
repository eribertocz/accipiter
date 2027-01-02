"""Unit tests of the fetch of the previous release for the upgrade test (TST-2.14), with
invented assets: nothing is downloaded."""
import contextlib
import hashlib
import io
import os
import pathlib
import tarfile
import tempfile
import unittest
import zipfile
from unittest import mock

import fetch_previous_release

PLATFORM = "linux-x86-64"
WINDOWS = "windows-x86-64"
PROGRAMS = {"accipiter": b"invented program", "accipiter-worker": b"invented worker"}


def tar_of(files):
    """Return a compressed tar archive of the invented `files`."""
    content = io.BytesIO()
    with tarfile.open(fileobj=content, mode="w:gz") as archive:
        for name, data in files.items():
            member = tarfile.TarInfo(name)
            member.size = len(data)
            archive.addfile(member, io.BytesIO(data))
    return content.getvalue()


def zip_of(files):
    """Return a zip archive of the invented `files`."""
    content = io.BytesIO()
    with zipfile.ZipFile(content, "w") as archive:
        for name, data in files.items():
            archive.writestr(name, data)
    return content.getvalue()


def unreachable(name):
    """A fetch of a release that cannot be reached."""
    raise fetch_previous_release.Unreachable(f"v0.10.0 {name} failed: URLError")


class FetchPreviousReleaseTest(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.root = pathlib.Path(self.temporary.name)
        self.arguments = ["--root", str(self.root)]

    def tearDown(self):
        self.temporary.cleanup()

    def run_main(self, fetch_asset, environment, pinned=b"", platform=PLATFORM):
        """Run the script on `platform`, whose pinned SHA-256 is that of `pinned`; return its status
        and its output."""
        output = io.StringIO()
        suffix = fetch_previous_release.ARCHIVES[platform][0]
        archives = {platform: (suffix, hashlib.sha256(pinned).hexdigest())}
        script = mock.patch.multiple(
            fetch_previous_release, ARCHIVES=archives, current_platform=lambda: platform)
        with script, mock.patch.dict(os.environ, environment, clear=True):
            with contextlib.redirect_stdout(output):
                status = fetch_previous_release.main(self.arguments, fetch_asset)
        return status, output.getvalue()

    def assert_nothing_installed(self):
        """Check that no program was written."""
        self.assertFalse(fetch_previous_release.destination(self.root).exists())

    def tst_2_14_the_programs_of_the_pinned_archive_are_installed_side_by_side(self):
        archive = tar_of({**PROGRAMS, "LICENSE": b"text"})
        asked = []
        status, output = self.run_main(lambda name: asked.append(name) or archive, {}, archive)
        self.assertEqual((status, output), (0, ""))
        self.assertEqual(asked, ["accipiter-0.10.0-linux-x86-64.tar.gz"])
        directory = fetch_previous_release.destination(self.root)
        self.assertEqual({path.name: path.read_bytes() for path in directory.iterdir()}, PROGRAMS)
        self.assertTrue(os.access(directory / "accipiter", os.X_OK))

    def tst_2_14_the_programs_of_windows_come_from_a_zip_archive(self):
        files = {f"{name}.exe": data for name, data in PROGRAMS.items()}
        archive = zip_of(files)
        self.assertEqual(self.run_main(lambda name: archive, {}, archive, WINDOWS), (0, ""))
        directory = fetch_previous_release.destination(self.root)
        self.assertEqual({path.name: path.read_bytes() for path in directory.iterdir()}, files)

    def tst_2_14_an_archive_with_another_sum_fails_unopened_even_outside_ci(self):
        opened = mock.patch.object(fetch_previous_release, "read_member")
        with opened as read_member:
            status, output = self.run_main(lambda name: tar_of(PROGRAMS), {}, b"another")
        self.assertEqual(status, 1)
        self.assertEqual(
            output,
            "FAIL previous-release\nTST-2.14: the SHA-256 of accipiter-0.10.0-linux-x86-64.tar.gz "
            "is not the pinned one\n",
        )
        read_member.assert_not_called()
        self.assert_nothing_installed()

    def tst_2_14_an_archive_that_lacks_a_program_fails(self):
        for platform, pack, name in ((PLATFORM, tar_of, "accipiter"),
                                     (WINDOWS, zip_of, "accipiter.exe")):
            archive = pack({name: b"invented program"})
            status, output = self.run_main(lambda _: archive, {}, archive, platform)
            self.assertEqual(status, 1)
            self.assertIn("lacks accipiter-worker", output)
            self.assert_nothing_installed()

    def tst_2_14_an_unreachable_release_skips_with_one_line_or_fails_in_ci(self):
        status, output = self.run_main(unreachable, {})
        self.assertEqual(status, 0)
        self.assertEqual(
            output,
            "skip previous-release (v0.10.0 accipiter-0.10.0-linux-x86-64.tar.gz failed: URLError)\n",
        )
        status, output = self.run_main(unreachable, {"CI": "true"})
        self.assertEqual(status, 1)
        self.assertTrue(output.startswith("FAIL previous-release\n"))
        self.assert_nothing_installed()

    def tst_2_14_every_platform_has_an_archive_with_a_pinned_sum(self):
        archives = fetch_previous_release.ARCHIVES
        self.assertEqual(set(archives), set(fetch_previous_release.HOSTS.values()))
        for _, digest in archives.values():
            self.assertRegex(digest, "^[0-9a-f]{64}$")


if __name__ == "__main__":
    unittest.main()
