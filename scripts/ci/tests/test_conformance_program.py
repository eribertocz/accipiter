"""Unit tests of the build of the program that the conformance suite runs (CFS-3.11)."""
import os
import pathlib
import tempfile
import unittest

import conformance_program

REAL = "the real clock"
INJECTED = "the injected clock"


def write(root, name, text):
    """Write `text` to the file `name` of `root`."""
    path = root / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


class ConformanceProgramTests(unittest.TestCase):
    """The copy of the sources differs from the repository in its clock alone."""

    def setUp(self):
        """Make an invented repository."""
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = pathlib.Path(directory.name) / "repository"
        self.copy = pathlib.Path(directory.name) / "copy"
        write(self.root, "Cargo.toml", "[workspace]\n")
        write(self.root, "README.md", "not read by the build\n")
        write(self.root, conformance_program.REAL_CLOCK, REAL)
        write(self.root, conformance_program.INJECTED_CLOCK, INJECTED)
        write(self.root, "crates/a/src/lib.rs", "a")

    def text(self, name):
        """The text of the file `name` of the copy."""
        return (self.copy / name).read_text(encoding="utf-8")

    def cfs_3_11_only_the_clock_of_the_copy_is_another(self):
        """The injected clock takes the place of the real one, which stays beside it."""
        conformance_program.copy_sources(self.root, self.copy)
        self.assertEqual(self.text(conformance_program.REAL_CLOCK), INJECTED)
        self.assertEqual(self.text(conformance_program.REAL_CLOCK_MOVED), REAL)
        self.assertEqual(self.text("crates/a/src/lib.rs"), "a")
        self.assertFalse((self.copy / "README.md").exists())
        real = (self.root / conformance_program.REAL_CLOCK).read_text(encoding="utf-8")
        self.assertEqual(real, REAL)

    def cfs_3_11_a_second_copy_writes_only_what_changed(self):
        """An unchanged file is left alone, a changed one written and a removed one deleted."""
        write(self.root, "crates/a/src/old.rs", "old")
        conformance_program.copy_sources(self.root, self.copy)
        kept = self.copy / "Cargo.toml"
        kept.write_text("[WORKSPACE]\n", encoding="utf-8")
        source = (self.root / "Cargo.toml").stat()
        os.utime(kept, ns=(source.st_atime_ns, source.st_mtime_ns))
        (self.root / "crates/a/src/old.rs").unlink()
        write(self.root, "crates/a/src/lib.rs", "a changed")
        conformance_program.copy_sources(self.root, self.copy)
        self.assertEqual(self.text("Cargo.toml"), "[WORKSPACE]\n")
        self.assertEqual(self.text("crates/a/src/lib.rs"), "a changed")
        self.assertFalse((self.copy / "crates/a/src/old.rs").exists())
