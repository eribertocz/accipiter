"""Tests of the CI side of the compatibility matrix (CIN-5, CIN-4.4).

`count_tests.py` counts a platform's test run, `write_compatibility_results.py` writes the results
file of a `ci` run, `find_compatibility_results.py` finds it for a release, and the builder turns
it into the matrix or fails.
"""
import contextlib
import io
import json
import pathlib
import sys
import tempfile
import unittest

import build_compatibility_matrix
import count_tests
import find_compatibility_results
import run
import write_compatibility_results as results

COMMIT = "0123456789abcdef0123456789abcdef01234567"
CARGO_TEST_LOG = """\
   Compiling accipiter-core v0.3.1
running 3 tests
test a ... ok
test result: ok. 3 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.01s

running 2 tests
test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.1s
Ran 40 tests in 0.2s
"""
WORKSPACE_FILES = {
    "Cargo.toml": '[workspace.package]\nversion = "0.3.1"\n',
    "Cargo.lock": (
        'version = 4\n\n[[package]]\nname = "duckdb"\nversion = "1.20001.0"\n\n'
        '[[package]]\nname = "menura-core"\nversion = "1.6.2"\n'
    ),
    "crates/accipiter-session/src/catalog/schema.rs": (
        '    required("contract", Node::OneOf(&["mergus_manifest"])),\n'
        '    required("contract_version", Node::Exactly(1)),\n'
    ),
    ".github/workflows/ci.yml": (
        "    env:\n"
        "      KEYCLOAK_IMAGE: quay.io/keycloak/keycloak:26.4.7@sha256:94\n"
        "      HYDRA_IMAGE: mirror.gcr.io/oryd/hydra:v2.3.0@sha256:b9\n"
    ),
}
GREEN_JOBS = [
    "format", "test", "fidelity", "platforms (macos-x86-64)", "platforms (macos-arm64)",
    "platforms (windows-x86-64)", "compatibility-results",
]


def job(name, conclusion="success"):
    """An invented job of a `ci` run, as the REST API lists it."""
    return {"name": name, "status": "completed", "conclusion": conclusion}


def workspace(directory):
    """Write the invented files the results are read from; return the root."""
    root = pathlib.Path(directory)
    for name, text in WORKSPACE_FILES.items():
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_text(text, encoding="utf-8")
    return root


def jobs_api(jobs):
    """A fake REST API that serves the jobs of run 7, page by page."""
    def fetch(path):
        page = int(path.rsplit("page=", 1)[1])
        batch = jobs[(page - 1) * 100:page * 100]
        return {"total_count": len(jobs), "jobs": batch}
    return fetch


def write_results(directory, jobs, counts=None):
    """Write the results file of an invented run and return its exit code, output and document."""
    root = workspace(directory)
    counts_directory = root / "counts"
    counts_directory.mkdir()
    for platform, (passed, total) in (counts or {}).items():
        (counts_directory / f"{platform}.json").write_text(
            json.dumps({"tests_passed": passed, "tests_total": total})
        )
    output = root / "compatibility-results.json"
    arguments = ["--run", "7", "--commit", COMMIT, "--counts", str(counts_directory),
                 "--output", str(output)]
    lines = io.StringIO()
    with contextlib.redirect_stdout(lines):
        code = results.main(arguments, jobs_api(jobs), root)
    document = json.loads(output.read_text()) if output.exists() else None
    return code, lines.getvalue().splitlines(), document


def build_matrix(directory, document):
    """Run the builder on a results document; return its exit code and its output lines."""
    path = pathlib.Path(directory) / "results.json"
    path.write_text(json.dumps(document))
    lines = io.StringIO()
    with contextlib.redirect_stdout(lines):
        code = build_compatibility_matrix.main(
            ["--results", str(path), "--output", f"{directory}/matrix"]
        )
    return code, lines.getvalue().splitlines()


class TestCountTests(unittest.TestCase):
    """The tests passed and the total of a platform's test run (CIN-5.2)."""

    def cin_5_2_counts_every_test_result_line(self):
        """Passed and total add up every `test result` line; ignored tests did not run."""
        self.assertEqual(count_tests.count(CARGO_TEST_LOG), (4, 5))

    def cin_5_2_log_without_test_results_fails(self):
        """A log with no `test result` line counts nothing, so it fails."""
        with tempfile.TemporaryDirectory() as directory:
            log = pathlib.Path(directory) / "test.log"
            log.write_text("error: could not compile\n")
            arguments = ["--log", str(log), "--platform", "macos-arm64", "--output", directory]
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(count_tests.main(arguments), 1)
            self.assertFalse((pathlib.Path(directory) / "macos-arm64.json").exists())

    def cin_5_2_counts_written_by_platform(self):
        """The counts of a platform are written to `<platform>.json`."""
        with tempfile.TemporaryDirectory() as directory:
            log = pathlib.Path(directory) / "test.log"
            log.write_text(CARGO_TEST_LOG)
            arguments = ["--log", str(log), "--platform", "macos-arm64", "--output", directory]
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(count_tests.main(arguments), 0)
            document = json.loads((pathlib.Path(directory) / "macos-arm64.json").read_text())
        self.assertEqual(document, {"tests_passed": 4, "tests_total": 5})

    def cin_5_2_check_output_is_kept_for_counting(self):
        """With `CHECK_LOG_DIRECTORY`, a check keeps the output of its commands in `<name>.log`."""
        with tempfile.TemporaryDirectory() as directory:
            command = f'"{sys.executable}" -c "print(\'test result: ok. 1 passed;\')"'
            self.assertEqual(run.run_check("test", [command], directory), (0, ["ok test"]))
            text = (pathlib.Path(directory) / "test.log").read_text()
        self.assertIn("test result: ok. 1 passed;", text)


class TestCompatibilityResults(unittest.TestCase):
    """The results file that the `ci` workflow writes on every push to `main` (CIN-5.1)."""

    def cin_5_2_rows_carry_the_fields_from_the_repository(self):
        """Each row's versions come from the lock file, the schema and the pinned images."""
        jobs = [job(name) for name in GREEN_JOBS]
        counts = {"linux-x86-64": (10, 10), "macos-arm64": (9, 9)}
        with tempfile.TemporaryDirectory() as directory:
            code, lines, document = write_results(directory, jobs, counts)
        self.assertEqual((code, lines), (0, ["ok compatibility-results"]))
        self.assertEqual(document["accipiter_version"], "0.3.1")
        self.assertEqual(document["commit"], COMMIT)
        self.assertNotIn("compatibility-results", document["checks"])
        linux = document["rows"][0]
        self.assertEqual(
            linux,
            {
                "platform": "linux-x86-64",
                "checks": ["test", "fidelity"],
                "menura_version": "1.6.2",
                "engine": "duckdb",
                "engine_version": "2.0.1",
                "manifest_contract_version": "1",
                "identity_providers": [
                    {"name": "Keycloak", "version": "26.4.7"},
                    {"name": "Hydra", "version": "2.3.0"},
                ],
                "tests_passed": 10,
                "tests_total": 10,
            },
        )
        platforms = [row["platform"] for row in document["rows"]]
        self.assertEqual(
            platforms, ["linux-x86-64", "macos-x86-64", "macos-arm64", "windows-x86-64"]
        )
        self.assertEqual(document["rows"][2]["checks"], ["platforms (macos-arm64)"])

    def cin_5_3_platform_whose_tests_do_not_run_has_no_row(self):
        """A platform without its test job in the run gets no row."""
        jobs = [job(name) for name in ("test", "fidelity", "platforms (macos-arm64)")]
        with tempfile.TemporaryDirectory() as directory:
            _, _, document = write_results(directory, jobs)
        self.assertEqual(
            [row["platform"] for row in document["rows"]], ["linux-x86-64", "macos-arm64"]
        )

    def cin_5_4_failed_jobs_are_written_with_their_conclusion(self):
        """Results are written even when a check failed, so the builder can report it."""
        jobs = [job("test", "failure"), job("fidelity", "cancelled")]
        with tempfile.TemporaryDirectory() as directory:
            code, _, document = write_results(directory, jobs)
        self.assertEqual(code, 0)
        self.assertEqual(document["checks"], {"test": "failure", "fidelity": "cancelled"})

    def cin_5_1_jobs_of_the_called_ci_workflow_keep_their_own_names(self):
        """In the release run, a job of `ci.yml` is named after the calling job too; its check
        keeps the name of the job of `ci.yml`, with the conclusion of the part that ran it."""
        jobs = [
            job("checks / test"),
            job("checks / compatibility-results", None),
            job("verify"),
            job("checks / platforms (macos-arm64)", "skipped"),
            job("platforms / test", "skipped"),
            job("platforms / platforms (macos-arm64)", "failure"),
        ]
        self.assertEqual(
            results.fetch_checks("7", jobs_api(jobs)),
            {"test": "success", "platforms (macos-arm64)": "failure", "verify": "success"},
        )

    def cin_5_2_jobs_are_read_page_by_page(self):
        """Every page of jobs of the run is read."""
        jobs = [job(f"job {number}") for number in range(150)]
        self.assertEqual(len(results.fetch_checks("7", jobs_api(jobs))), 150)

    def cin_5_2_unreadable_engine_version_fails(self):
        """A DuckDB crate version that does not encode the engine version is not guessed."""
        with self.assertRaises(results.ResultsError):
            results.engine_version("1.4.1")
        self.assertEqual(results.engine_version("1.10502.0"), "1.5.2")


class TestReleaseMatrixFromResults(unittest.TestCase):
    """The release builds the matrix from the results of the tag commit, or fails (CIN-5.4)."""

    def cin_5_1_green_results_write_the_matrix(self):
        """Results present and green: the builder writes the matrix."""
        jobs = [job(name) for name in GREEN_JOBS]
        with tempfile.TemporaryDirectory() as directory:
            _, _, document = write_results(directory, jobs, {"linux-x86-64": (10, 10)})
            code, lines = build_matrix(directory, document)
            written = json.loads((pathlib.Path(directory) / "matrix" / "compatibility-matrix.json")
                                 .read_text())
        self.assertEqual((code, lines), (0, ["ok compatibility-matrix"]))
        self.assertEqual(written["rows"][0]["engine_version"], "2.0.1")
        self.assertEqual(written["rows"][0]["identity_providers"], ["Keycloak 26.4.7", "Hydra 2.3.0"])
        self.assertEqual(written["rows"][0]["mcp_protocol_version"], "n/a")

    def cin_5_4_failed_check_of_a_row_fails(self):
        """A check a row depends on failed: the builder fails and writes nothing."""
        jobs = [job("test"), job("fidelity", "failure")]
        with tempfile.TemporaryDirectory() as directory:
            _, _, document = write_results(directory, jobs)
            code, lines = build_matrix(directory, document)
            self.assertFalse((pathlib.Path(directory) / "matrix").exists())
        self.assertEqual(code, 1)
        self.assertIn(
            "CIN-5.4: check 'fidelity' of row linux-x86-64/duckdb did not pass (failure)", lines
        )

    def cin_5_4_missing_check_of_a_row_fails(self):
        """A check a row depends on is missing from the results: the builder fails."""
        jobs = [job("test"), job("fidelity")]
        with tempfile.TemporaryDirectory() as directory:
            _, _, document = write_results(directory, jobs)
            del document["checks"]["fidelity"]
            code, lines = build_matrix(directory, document)
        self.assertEqual(code, 1)
        self.assertIn("CIN-5.4: check 'fidelity' of row linux-x86-64/duckdb did not run", lines)

    def cin_5_4_tag_commit_without_ci_run_fails(self):
        """No `ci` push run on the tag commit: nothing to build the matrix from."""
        def fetch(path):
            return {"total_count": 0, "workflow_runs": []}
        code, lines = find(fetch)
        self.assertEqual(code, 1)
        self.assertEqual(
            lines, ["FAIL compatibility-results", f"CIN-5.4: no ci push run on commit {COMMIT}"]
        )

    def cin_5_4_missing_artifact_fails(self):
        """The `ci` run of the tag commit has no `compatibility-results` artifact: the job fails."""
        code, lines = find(release_api(artifacts=[{"name": "compatibility-results",
                                                    "expired": True}]))
        self.assertEqual(code, 1)
        self.assertEqual(
            lines,
            [
                "FAIL compatibility-results",
                f"CIN-5.4: ci run 12 of commit {COMMIT} has no artifact compatibility-results",
            ],
        )

    def cin_4_4_latest_run_with_its_artifact_is_found(self):
        """The latest `ci` push run of the commit is chosen and written as a step output."""
        artifacts = [{"name": "compatibility-results", "expired": False}]
        with tempfile.TemporaryDirectory() as directory:
            output = pathlib.Path(directory) / "github-output"
            code, lines = find(release_api(artifacts), output)
            written = output.read_text()
        self.assertEqual((code, lines), (0, ["ok compatibility-results"]))
        self.assertEqual(written, "run=12\n")


def release_api(artifacts):
    """A fake REST API with two `ci` push runs of the commit; the later one has `artifacts`."""
    documents = {
        f"actions/workflows/ci.yml/runs?event=push&head_sha={COMMIT}&per_page=100": {
            "total_count": 2,
            "workflow_runs": [{"id": 5, "head_sha": COMMIT}, {"id": 12, "head_sha": COMMIT}],
        },
        "actions/runs/12/artifacts?name=compatibility-results&per_page=100": {
            "total_count": len(artifacts),
            "artifacts": artifacts,
        },
    }
    return documents.__getitem__


def find(fetch, output=None):
    """Run the finder; return its exit code and its output lines."""
    arguments = ["--commit", COMMIT]
    if output is not None:
        arguments += ["--github-output", str(output)]
    lines = io.StringIO()
    with contextlib.redirect_stdout(lines):
        code = find_compatibility_results.main(arguments, fetch)
    return code, lines.getvalue().splitlines()


if __name__ == "__main__":
    unittest.main()
