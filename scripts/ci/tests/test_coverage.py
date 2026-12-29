"""Unit tests of the `coverage` check (CIN-1.11)."""
import pathlib
import re
import tempfile
import unittest

import check_coverage
import workspace

CRATES = ("accipiter-core", "accipiter-cache", "accipiter-windows-acl", "accipiter-benchmarks")
FLOORS = '[floors]\n"accipiter-core" = 75\n"accipiter-cache" = 100\n'


def report(root, core_covered, core_count=100):
    """A report of `cargo llvm-cov` with one file of the core, a test file and a file of the
    excepted crate."""
    def measured(relative, count, covered):
        return {
            "filename": str(root / relative),
            "summary": {"lines": {"count": count, "covered": covered}},
        }

    return {
        "data": [
            {
                "files": [
                    measured("crates/accipiter-core/src/lib.rs", core_count, core_covered),
                    measured("crates/accipiter-core/tests/path.rs", 50, 0),
                    measured("crates/accipiter-windows-acl/src/lib.rs", 10, 0),
                ]
            }
        ]
    }


def violations(core_covered, floors=FLOORS):
    """Run the check on an invented workspace of four crates."""
    with tempfile.TemporaryDirectory() as directory:
        root = pathlib.Path(directory).resolve()
        (root / "Cargo.toml").write_text(
            '[workspace]\nresolver = "3"\nmembers = ["crates/*"]\n', encoding="utf-8"
        )
        (root / "coverage-floors.toml").write_text(floors, encoding="utf-8")
        for name in CRATES:
            source = root / "crates" / name / "src"
            source.mkdir(parents=True)
            (source / "lib.rs").write_text("//! Invented.\n", encoding="utf-8")
            (source.parent / "Cargo.toml").write_text(
                f'[package]\nname = "{name}"\n', encoding="utf-8"
            )
        return check_coverage.violations(report(root, core_covered), root)


class CoverageTests(unittest.TestCase):
    """Each crate is compared with its floor."""

    def cin_1_11_a_crate_at_its_floor_passes(self):
        """A crate at its floor passes; a crate with no line and the excepted crates pass."""
        self.assertEqual(violations(75), [])

    def cin_1_11_a_crate_below_its_floor_fails(self):
        """Row 18: a crate below its floor fails, naming the crate, its coverage and its floor;
        the lines of its integration tests do not count."""
        self.assertEqual(
            violations(74),
            ["CIN-1.11: accipiter-core covers 74.00% of its lines, below its floor 75"],
        )

    def cin_1_11_every_crate_has_a_floor_and_core_floors_are_at_least_75(self):
        """A crate without a floor, a floor below 75 for a core crate, a floor for an excepted
        crate and a floor that is not a whole percentage fail."""
        self.assertEqual(
            violations(75, '[floors]\n"accipiter-core" = 75\n'),
            ["CIN-1.11: accipiter-cache has no floor in coverage-floors.toml"],
        )
        self.assertEqual(
            violations(75, '[floors]\n"accipiter-core" = 74\n"accipiter-cache" = 100\n'),
            ["CIN-1.11: the floor of accipiter-core is 74, below 75"],
        )
        floors = FLOORS + '"accipiter-windows-acl" = 0\n"accipiter-cache-two" = 1\n'
        self.assertEqual(
            violations(75, floors),
            [
                "CIN-1.11: coverage-floors.toml has a floor for accipiter-cache-two, "
                "which takes none",
                "CIN-1.11: coverage-floors.toml has a floor for accipiter-windows-acl, "
                "which takes none",
            ],
        )
        self.assertEqual(
            violations(75, '[floors]\n"accipiter-core" = 75.5\n"accipiter-cache" = 100\n'),
            ["CIN-1.11: the floor of accipiter-core is not a whole percentage"],
        )


class ProfileTests(unittest.TestCase):
    """The profiles of the programs that a test runs."""

    def cin_1_11_a_killed_program_leaves_a_whole_profile_and_no_failure_is_hidden(self):
        """The recipe keeps each profile whole while its program runs, and merges with the default
        of `cargo-llvm-cov`, which fails at the first unreadable profile."""
        justfile = (workspace.REPOSITORY_ROOT / "justfile").read_text(encoding="utf-8")
        (command,) = re.findall(r"cargo llvm-cov [^\"]*", justfile)
        self.assertIn(" --continuous-mode ", command)
        self.assertNotIn("--failure-mode", command)


if __name__ == "__main__":
    unittest.main()
