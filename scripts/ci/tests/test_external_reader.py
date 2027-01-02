"""Tests of the installation of the program that reads the exported files (CIN-1.14)."""
import contextlib
import io
import pathlib
import re
import tempfile
import unittest
from unittest import mock

import external_reader


class ExternalReaderTests(unittest.TestCase):
    """The reader is installed only as its requirements pin it."""

    def outcome(self, environment):
        """Run the program when the installation fails; return its exit code and its output."""
        failing = mock.Mock(side_effect=external_reader.ReaderError("no network"))
        written = io.StringIO()
        with (
            mock.patch.object(external_reader, "install", failing),
            mock.patch.dict("os.environ", environment, clear=True),
            contextlib.redirect_stdout(written),
            contextlib.redirect_stderr(io.StringIO()),
        ):
            return external_reader.main(["file.parquet"]), written.getvalue()

    def cin_1_14_every_package_is_pinned_by_version_and_hash(self):
        lines = external_reader.REQUIREMENTS.read_text(encoding="utf-8").splitlines()
        lines = [line for line in lines if not line.startswith("#")]
        self.assertEqual(lines[0], "pyarrow==27.0.0 \\")
        for line in lines[1:]:
            self.assertRegex(line, re.compile(r"^    --hash=sha256:[0-9a-f]{64}( \\)?$"))

    def cin_1_14_only_wheels_with_their_hash_are_installed(self):
        run = mock.Mock(return_value=mock.Mock(returncode=0))
        with mock.patch.object(external_reader.subprocess, "run", run):
            external_reader.pip(pathlib.Path("place"), external_reader.REQUIREMENTS)
        command = run.call_args.args[0]
        for option in ("--require-hashes", "--no-deps", "--only-binary"):
            self.assertIn(option, command)

    def cin_1_14_another_pin_installs_again_and_the_same_one_does_not(self):
        with tempfile.TemporaryDirectory() as folder, \
                mock.patch.object(external_reader.venv, "create",
                                  lambda place, with_pip: place.mkdir()):
            requirements = pathlib.Path(folder, "requirements.txt")
            installer = mock.Mock()
            for pinned, times in (("one", 1), ("one", 1), ("two", 2)):
                requirements.write_text(pinned, encoding="utf-8")
                external_reader.install(pathlib.Path(folder, "place"), requirements, installer)
                self.assertEqual(installer.call_count, times)

    def rcp_7_1_without_network_the_reading_is_skipped_only_outside_ci(self):
        code, written = self.outcome({})
        self.assertEqual((code, written), (0, "skip external-reader (no network)\n"))
        self.assertEqual(self.outcome({"CI": "true"}), (1, ""))


if __name__ == "__main__":
    unittest.main()
