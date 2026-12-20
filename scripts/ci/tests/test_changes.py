"""Tests of the decision of the `changes` job (CIN-1.5, CIN-1.6) and of the order of the jobs that
depend on it (CIN-1.7): cases 13, 14, 15, 17 and 18 of continuous-integration.md."""
import os
import re
import tempfile
import unittest
from unittest import mock

import changes
import check_workflows
import pull_request
import workspace
from test_release_workflow import parse_jobs

WORKFLOWS = workspace.REPOSITORY_ROOT / ".github" / "workflows"
# An invented specification file that no code reads, in the place of `spec/roadmap.md` of the
# cases: naming the real file here would make this test a reader of it (CIN-1.6).
SPECIFICATION_ONLY = "spec/invented-notes.md"
PATH_FILTER = re.compile(r"^\s+paths(?:-ignore)?\s*:")
JOB_START = re.compile(r"^(?:  [A-Za-z0-9_-]+:\s*$|\S)")
DECISION = "needs.changes.outputs.code == 'true'"
QUICK_CHECKS = ["format", "lint", "unsafe", "size", "test"]
# The code checks of CIN-1.5 that exist, by the job that runs them, per workflow.
CODE_CHECK_JOBS = {
    "ci.yml": ("quick", "checks", "platforms", "identity-providers", "object-storage"),
    "conformance.yml": ("checks",),
    "boundaries.yml": ("boundaries",),
    "openapi.yml": ("openapi",),
}
# The code check jobs with a matrix: skipped step by step, so each variant reports its own name.
MATRIX_JOBS = {"ci.yml": ("quick", "checks", "platforms"), "conformance.yml": ("checks",)}
# The jobs whose checks always run (CIN-1.5).
ALWAYS_RUN_JOBS = {"conformance.yml": ("rule-coverage",), "contracts.yml": ("contracts",)}
SERVER_AND_PLATFORM_JOBS = ("platforms", "identity-providers", "object-storage")


def decide(changed, event_name="pull_request"):
    """Decide with the real specification scope and the real list of files code reads."""
    return changes.code_checks_run(
        event_name, changed, pull_request.read_scope(), changes.read_code_reads()
    )


def jobs(name):
    """Return the parsed jobs of one workflow of this repository."""
    return parse_jobs((WORKFLOWS / name).read_text(encoding="utf-8"))


def path_filtered(name):
    """Whether the `on:` block of one workflow filters its runs by path."""
    lines = (WORKFLOWS / name).read_text(encoding="utf-8").splitlines()
    _, block = check_workflows.top_level_block(lines, "on")
    return any(PATH_FILTER.match(line) for line in block)


def job_lines(name, job):
    """Return the lines of one job of a workflow of this repository."""
    lines = (WORKFLOWS / name).read_text(encoding="utf-8").splitlines()
    start = lines.index(f"  {job}:")
    end = next(
        (index for index in range(start + 1, len(lines)) if JOB_START.match(lines[index])),
        len(lines),
    )
    return lines[start + 1:end]


def step_conditions(name, job):
    """Return the `if:` of every step of one job, or an empty text for a step without one."""
    conditions = []
    for line in job_lines(name, job):
        if line.startswith("      - "):
            conditions.append("")
        if conditions and line.startswith("        if: "):
            conditions[-1] = line[len("        if: "):]
    return conditions


def matrix_checks(name, job):
    """Return the `check` matrix of one job, in order."""
    lines = (WORKFLOWS / name).read_text(encoding="utf-8").splitlines()
    start = lines.index(f"  {job}:")
    checks, inside = [], False
    for line in lines[start + 1:]:
        if line.startswith("  ") and not line.startswith("   "):
            break
        if line.strip() == "check:":
            inside = True
        elif inside and line.strip().startswith("- "):
            checks.append(line.strip()[2:])
        elif inside:
            break
    return checks


class DecisionTests(unittest.TestCase):
    """When the code checks run."""

    def cin_1_5_roadmap_only_skips_code_checks(self):
        """Case 13: a pull request that changes only `spec/roadmap.md` skips the code checks."""
        self.assertFalse(decide([SPECIFICATION_ONLY]))

    def cin_1_6_file_read_by_code_runs_every_check(self):
        """Case 14: a pull request that changes only `spec/reference/error-codes.md` runs all."""
        self.assertTrue(decide(["spec/reference/error-codes.md"]))

    def cin_1_6_directory_read_by_code_runs_every_check(self):
        """A file below a listed directory, `spec/contracts/`, runs every check."""
        self.assertTrue(decide([SPECIFICATION_ONLY, "spec/contracts/schemas/error.schema.json"]))

    def cin_1_5_specification_and_code_runs_every_check(self):
        """Case 15: a pull request that changes `spec/roadmap.md` and one code file runs all."""
        self.assertTrue(decide(["crates/accipiter-core/src/lib.rs", SPECIFICATION_ONLY]))

    def cin_1_5_push_to_main_runs_every_check(self):
        """Case 17: a push to `main` that changes only `spec/` runs every check."""
        self.assertTrue(decide([SPECIFICATION_ONLY], event_name="push"))

    def cin_1_5_schedule_runs_every_check(self):
        """A scheduled run runs every check."""
        self.assertTrue(decide([], event_name="schedule"))

    def cin_1_5_empty_pull_request_runs_every_check(self):
        """A pull request with no changed file is not specification-only."""
        self.assertTrue(decide([]))

    def cin_1_6_list_names_the_files_code_reads(self):
        """The list holds at least the files that the issue of CIN-1.6 names."""
        entries = changes.read_code_reads()
        for path in (
            "spec/behavior/errors.md",
            "spec/reference/error-codes.md",
            "spec/reference/configuration.md",
            "spec/doors/api/openapi.yaml",
            "spec/contracts/",
            "spec/INDEX.md",
        ):
            self.assertTrue(pull_request.covered(path, entries), path)


class OutputTests(unittest.TestCase):
    """The `changes` job writes its decision to the step outputs."""

    def cin_1_5_push_writes_code_true(self):
        """A push writes `code=true` without reading the history."""
        with tempfile.TemporaryDirectory() as directory:
            output = os.path.join(directory, "output")
            environment = {"GITHUB_EVENT_NAME": "push", "GITHUB_OUTPUT": output}
            with mock.patch.dict(os.environ, environment), mock.patch("builtins.print"):
                self.assertEqual(changes.main(), 0)
            with open(output, encoding="utf-8") as file:
                self.assertEqual(file.read(), "code=true\n")


class WorkflowOrderTests(unittest.TestCase):
    """The workflows skip code checks by a job-level `if:` and run the matrix after Linux."""

    def cin_1_5_every_code_check_depends_on_the_decision(self):
        """Every code check job needs `changes` and is skipped by its output, never by paths."""
        for name, job_names in CODE_CHECK_JOBS.items():
            parsed = jobs(name)
            self.assertIn("changes", parsed, name)
            for job in job_names:
                self.assertIn("changes", parsed[job]["needs"], f"{name} {job}")
                if job in MATRIX_JOBS.get(name, ()):
                    self.assertIsNone(parsed[job]["if"], f"{name} {job}")
                    for condition in step_conditions(name, job):
                        self.assertTrue(condition.startswith(DECISION), f"{name} {job}")
                else:
                    self.assertEqual(parsed[job]["if"], DECISION, f"{name} {job}")
            self.assertFalse(path_filtered(name), name)

    def cin_1_5_other_checks_always_run(self):
        """The checks that are not code checks have no decision on them."""
        for name, job_names in ALWAYS_RUN_JOBS.items():
            parsed = jobs(name)
            for job in job_names:
                self.assertEqual(parsed[job]["needs"], [], f"{name} {job}")
                self.assertIsNone(parsed[job]["if"], f"{name} {job}")

    def cin_1_7_platforms_and_servers_wait_for_linux_checks(self):
        """Case 18: the platforms and the server checks need the five quick Linux checks."""
        self.assertEqual(matrix_checks("ci.yml", "quick"), QUICK_CHECKS)
        parsed = jobs("ci.yml")
        for job in SERVER_AND_PLATFORM_JOBS:
            self.assertIn("quick", parsed[job]["needs"], job)


if __name__ == "__main__":
    unittest.main()
