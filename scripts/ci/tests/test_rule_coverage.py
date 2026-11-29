"""Unit tests of the `rule-coverage` check (CFS-3.1, CFS-4.1, CFS-4.2, CFS-4.5, TST-1.4)."""
import contextlib
import io
import pathlib
import shutil
import tempfile
import unittest

import check_rule_coverage
from fixtures import fixture

BASE = fixture("coverage", "base")
PREFIXES = {"ADM", "ERR", "IDN", "TEC", "TST"}


@contextlib.contextmanager
def repository(changes=None, removed=()):
    """Copy the invented repository, write `changes` and delete `removed`; yield its root."""
    with tempfile.TemporaryDirectory() as directory:
        root = pathlib.Path(directory) / "repository"
        shutil.copytree(BASE, root)
        for name, text in (changes or {}).items():
            (root / name).parent.mkdir(parents=True, exist_ok=True)
            (root / name).write_text(text, encoding="utf-8")
        for name in removed:
            (root / name).unlink()
        yield root


def run(root, *arguments):
    """Run the command on `root`; return the exit code and the lines printed."""
    output = io.StringIO()
    with contextlib.redirect_stdout(output):
        code = check_rule_coverage.main([*arguments, "--root", str(root)])
    return code, output.getvalue().splitlines()


class RuleCoverageTests(unittest.TestCase):
    """The coverage cases of `spec/engineering/conformance-suite.md`."""

    def cfs_4_5_everything_covered_passes_in_both_modes(self):
        """Cases and tests cover every rule; an exempt rule is never required."""
        self.assertEqual(run(BASE), (0, ["ok rule-coverage"]))
        self.assertEqual(run(BASE, "--release"), (0, ["ok rule-coverage"]))

    def cfs_4_1_case_citing_a_rule_that_does_not_exist_fails(self):
        """Case 1: a case citing a rule that does not exist fails."""
        case = 'id = "adm-ghost-001"\nrules = ["ADM-9.9"]\n'
        with repository({"conformance/parity/adm-ghost-001.toml": case}) as root:
            code, lines = run(root)
        self.assertEqual(code, 1)
        self.assertIn(
            "CFS-4.1: case adm-ghost-001 (conformance/parity/adm-ghost-001.toml) cites ADM-9.9, "
            "which does not exist",
            lines,
        )

    def cfs_4_1_test_citing_a_rule_or_section_that_does_not_exist_fails(self):
        """A test named after a missing rule or section fails; another prefix is not a rule."""
        source = "fn idn_3_99_x() {}\nfn tec_5_x() {}\nfn abc_1_2_not_a_prefix() {}\n"
        with repository({"crates/accipiter-x/src/extra.rs": source}) as root:
            code, lines = run(root)
        self.assertEqual(code, 1)
        self.assertEqual(
            lines[1:],
            [
                "CFS-4.1: test idn_3_99_x (crates/accipiter-x/src/extra.rs) cites IDN-3.99, "
                "which does not exist",
                "CFS-4.1: test tec_5_x (crates/accipiter-x/src/extra.rs) cites TEC-5, "
                "which does not exist",
            ],
        )

    def cfs_3_1_uncovered_rule_fails_in_release_mode_and_is_pending_otherwise(self):
        """Case 2: a rule of the scope with neither case nor test."""
        with repository(removed=["scripts/tests/test_checks.py"]) as root:
            self.assertEqual(run(root), (0, ["ok rule-coverage", "pending 0.2.0: IDN-3.7"]))
            self.assertEqual(
                run(root, "--release"),
                (1, ["FAIL rule-coverage",
                     "CFS-3.1: IDN-3.7 of 0.2.0 has neither a case nor a test"]),
            )

    def cfs_4_5_uncovered_rule_of_an_earlier_version_fails(self):
        """An uncovered rule of a version before the workspace version fails in a pull request."""
        with repository(removed=["conformance/cases/adm/adm-config-001.toml"]) as root:
            code, lines = run(root)
        self.assertEqual(code, 1)
        self.assertEqual(lines[1:], ["CFS-4.5: ADM-2.4 of 0.1.0 has neither a case nor a test"])

    def cfs_4_5_later_versions_are_not_required(self):
        """TEC-4.1, of 0.3.0, is neither required nor pending in 0.2.0."""
        _, pending = check_rule_coverage.evaluate(BASE)
        self.assertEqual(pending, [])

    def cfs_4_2_letter_suffix_with_and_without_test_prefix(self):
        """`adm_2_4a_x` and `test_adm_2_4a_x` both cite ADM-2.4a."""
        for name in ("adm_2_4a_x", "test_adm_2_4a_x"):
            self.assertEqual(check_rule_coverage.test_identifier(name, PREFIXES), "ADM-2.4a")

    def cfs_4_2_test_names_give_rules_sections_or_nothing(self):
        """Lower case, `-` and `.` as `_`; a section; other names cite nothing."""
        expected = {
            "idn_3_7": "IDN-3.7",
            "err_1_2_codes": "ERR-1.2",
            "tec_4_canonical": "TEC-4",
            "sha_256_digest": None,
            "test_helper": None,
            "adm_2_4ab_x": "ADM-2.4ab",
        }
        for name, identifier in expected.items():
            self.assertEqual(check_rule_coverage.test_identifier(name, PREFIXES), identifier, name)

    def cfs_4_2_test_with_letter_suffix_covers_the_rule(self):
        """Only `test_adm_2_4a_x` covers ADM-2.4a."""
        source = "#[test]\nfn test_adm_2_4a_x() {}\n"
        with repository({"crates/accipiter-x/src/lib.rs": source}) as root:
            self.assertEqual(run(root, "--release"), (0, ["ok rule-coverage"]))

    def tst_1_4_traceability_lists_every_rule_of_the_scope_with_its_tests(self):
        """`just traceability`: one row per rule up to the workspace version."""
        with tempfile.TemporaryDirectory() as directory:
            path = pathlib.Path(directory) / "target" / "traceability.md"
            code, lines = run(BASE, "--traceability", str(path))
            table = path.read_text(encoding="utf-8").splitlines()
        self.assertEqual((code, lines), (0, ["ok traceability"]))
        self.assertEqual(table[0], "# Traceability of 0.2.0")
        self.assertEqual(
            [line for line in table if line.startswith("| ") and "Rule" not in line],
            [
                "| ADM-2.4 | 0.1.0 | `case adm-config-001` |",
                "| ADM-2.4a | 0.2.0 | `adm_2_4a_flag_is_read` |",
                "| ERR-1.2 | 0.2.0 | `err_1_2_registry_codes_only` |",
                "| IDN-3.7 | 0.2.0 | `test_idn_3_7_audience_checked` |",
            ],
        )

    def tst_1_4_traceability_shows_uncovered_rules(self):
        """A rule without a test is listed with none."""
        with repository(removed=["scripts/tests/openapi_test.py"]) as root:
            table = check_rule_coverage.traceability(root)
        self.assertIn("| ERR-1.2 | 0.2.0 | none |", table.splitlines())

    def cfs_4_5_usage_error(self):
        """Release mode and the traceability table are not asked for together."""
        with contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(check_rule_coverage.main(["--release", "--traceability", "x"]), 2)


if __name__ == "__main__":
    unittest.main()
