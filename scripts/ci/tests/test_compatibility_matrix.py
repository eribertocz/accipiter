"""Unit tests of the compatibility matrix builder (CIN-5, continuous-integration.md case 9)."""
import contextlib
import io
import json
import pathlib
import tempfile
import unittest

import build_compatibility_matrix as matrix

FIELDS_OF_CIN_5_2 = [
    "accipiter_version",
    "commit",
    "platform",
    "menura_version",
    "engine",
    "engine_version",
    "time_zone_data_version",
    "manifest_contract_version",
    "identity_providers",
    "mcp_protocol_version",
    "adbc_driver_version",
    "tests_passed",
    "tests_total",
]


def results(rows, checks=None):
    """Invented CI results of a tag commit."""
    return {
        "accipiter_version": "0.3.0",
        "commit": "0123456789abcdef0123456789abcdef01234567",
        "checks": {"conformance": "success", "fidelity": "success"} if checks is None else checks,
        "rows": rows,
    }


def clickhouse_row(checks=("conformance", "fidelity")):
    """An invented row with every field of CIN-5.2 that 0.3.0 can have."""
    return {
        "platform": "linux-x86-64",
        "checks": list(checks),
        "menura_version": "1.4.0",
        "engine": "clickhouse",
        "engine_version": "25.8.2",
        "time_zone_data_version": "2026a",
        "manifest_contract_version": "1.0.0",
        "identity_providers": [{"name": "keycloak", "version": "26.4.0"}],
        "tests_passed": 120,
        "tests_total": 120,
    }


def run(arguments):
    """Run the entry point and return its exit code and its output lines."""
    output = io.StringIO()
    with contextlib.redirect_stdout(output), contextlib.redirect_stderr(io.StringIO()):
        code = matrix.main(arguments)
    return code, output.getvalue().splitlines()


class CompatibilityMatrixTests(unittest.TestCase):
    """The rows of CIN-5.2 and the failure of CIN-5.4."""

    def cin_5_2_row_has_every_field(self):
        """A row holds every field of CIN-5.2, in order; a field the version lacks is `n/a`."""
        rows, problems = matrix.build(results([clickhouse_row()]))
        self.assertEqual(problems, [])
        self.assertEqual(list(rows[0]), FIELDS_OF_CIN_5_2)
        self.assertEqual(rows[0]["accipiter_version"], "0.3.0")
        self.assertEqual(rows[0]["identity_providers"], ["keycloak 26.4.0"])
        self.assertEqual(rows[0]["mcp_protocol_version"], "n/a")
        self.assertEqual(rows[0]["adbc_driver_version"], "n/a")

    def cin_5_2_markdown_table_has_a_column_per_field(self):
        """The Markdown table has one column per field and one line per row."""
        rows, _ = matrix.build(results([clickhouse_row()]))
        lines = matrix.markdown(rows).splitlines()
        self.assertEqual(lines[2].count("|"), len(FIELDS_OF_CIN_5_2) + 1)
        self.assertIn("| clickhouse | 25.8.2 | 2026a | 1.0.0 | keycloak 26.4.0 | n/a |", lines[4])

    def cin_5_4_row_whose_check_did_not_run_fails(self):
        """Case 9: a row whose check did not run makes the builder fail and write nothing."""
        with tempfile.TemporaryDirectory() as directory:
            path = pathlib.Path(directory) / "results.json"
            path.write_text(json.dumps(results([clickhouse_row()], {"conformance": "success"})))
            code, lines = run(["--results", str(path), "--output", f"{directory}/matrix"])
            self.assertFalse((pathlib.Path(directory) / "matrix").exists())
        self.assertEqual(code, 1)
        self.assertEqual(
            lines,
            [
                "FAIL compatibility-matrix",
                "CIN-5.4: check 'fidelity' of row linux-x86-64/clickhouse did not run",
            ],
        )

    def cin_5_4_row_whose_check_failed_fails(self):
        """A row whose check did not pass makes the builder fail."""
        _, problems = matrix.build(
            results([clickhouse_row()], {"conformance": "failure", "fidelity": "success"})
        )
        self.assertEqual(
            problems,
            ["CIN-5.4: check 'conformance' of row linux-x86-64/clickhouse did not pass (failure)"],
        )

    def cin_5_4_row_without_checks_fails(self):
        """A row that depends on no check is not verified, so the builder fails."""
        _, problems = matrix.build(results([clickhouse_row(checks=())]))
        self.assertEqual(problems, ["CIN-5.4: row linux-x86-64/clickhouse depends on no check"])

    def cin_5_4_missing_results_file_fails(self):
        """No results file means the checks did not run."""
        code, lines = run(["--results", "/nonexistent/results.json", "--output", "/nonexistent"])
        self.assertEqual(code, 1)
        self.assertEqual(lines[0], "FAIL compatibility-matrix")

    def cin_5_1_matrix_written_from_green_results(self):
        """Green results write the JSON document and the Markdown table."""
        with tempfile.TemporaryDirectory() as directory:
            path = pathlib.Path(directory) / "results.json"
            path.write_text(json.dumps(results([clickhouse_row()])))
            code, lines = run(["--results", str(path), "--output", directory])
            document = json.loads((pathlib.Path(directory) / matrix.JSON_NAME).read_text())
            self.assertTrue((pathlib.Path(directory) / matrix.MARKDOWN_NAME).is_file())
        self.assertEqual((code, lines), (0, ["ok compatibility-matrix"]))
        self.assertEqual(document["rows"][0]["engine"], "clickhouse")

    def cin_5_1_matrix_required_from_0_3_0(self):
        """The matrix is published from 0.3.0 on, not before."""
        self.assertEqual(run(["--required", "0.2.9"]), (0, ["false"]))
        self.assertEqual(run(["--required", "0.3.0"]), (0, ["true"]))
        self.assertEqual(run(["--required", "1.0.0"]), (0, ["true"]))


if __name__ == "__main__":
    unittest.main()
