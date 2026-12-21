"""Tests of the decision of the `changes` job (CIN-1.5, CIN-1.6) and of the order of the jobs that
depend on it (CIN-1.7): cases 13, 14, 15, 17, 18 and 21 to 23 of continuous-integration.md."""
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
MATRIX_DECISION = "needs.changes.outputs[matrix.check] == 'true'"
QUICK_CHECKS = ["format", "lint", "unsafe", "size", "test"]
# The code checks of CIN-1.5 that exist, by the job that runs them, per workflow.
CODE_CHECK_JOBS = {
    "ci.yml": {
        "quick": QUICK_CHECKS,
        "checks": ["dependencies", "dependency-graph", "fidelity"],
        "coverage": ["coverage"],
        "platforms": ["platforms"],
        "identity-providers": ["identity-providers"],
        "object-storage": ["object-storage"],
    },
    "conformance.yml": {"checks": ["error-registry", "conformance"]},
    "boundaries.yml": {"boundaries": ["boundaries"]},
    "openapi.yml": {"openapi": ["openapi"]},
}
WORKFLOW_CHECKS = {
    name: [check for checks in job_checks.values() for check in checks]
    for name, job_checks in CODE_CHECK_JOBS.items()
}
EVERY_CHECK = frozenset(changes.CODE_CHECKS)
# Every code check but the platforms, which a pull request never runs (CIN-1.7).
EVERY_PULL_REQUEST_CHECK = EVERY_CHECK - {"platforms"}
# The code check jobs with a matrix: skipped step by step, so each variant reports its own name.
MATRIX_JOBS = {"ci.yml": ("quick", "checks", "platforms"), "conformance.yml": ("checks",)}
# The jobs whose checks always run (CIN-1.5).
ALWAYS_RUN_JOBS = {"conformance.yml": ("rule-coverage",), "contracts.yml": ("contracts",)}
SERVER_AND_PLATFORM_JOBS = ("platforms", "identity-providers", "object-storage")


def decide(changed, event_name="pull_request"):
    """Return the code checks that run, with the real scope and the real list of files code reads."""
    return changes.checks_to_run(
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


def decision_of(checks):
    """Return the condition that skips a job of one check, or a matrix job of several."""
    if len(checks) > 1:
        return MATRIX_DECISION
    return f"needs.changes.outputs.{checks[0]} == 'true'"


def decision_outputs(name):
    """Return the outputs of the `changes` job of one workflow, by name."""
    found, inside = {}, False
    for line in job_lines(name, "changes"):
        if line == "    outputs:":
            inside = True
        elif inside and line.startswith("      "):
            key, value = line.strip().split(": ", 1)
            found[key] = value
        else:
            inside = False
    return found


class DecisionTests(unittest.TestCase):
    """Which code checks run."""

    def cin_1_5_roadmap_only_skips_code_checks(self):
        """Case 13 (CIN-1.5): a pull request that changes only `spec/roadmap.md` skips them."""
        self.assertEqual(decide([SPECIFICATION_ONLY]), frozenset())

    def cin_1_6_file_read_by_code_runs_every_check(self):
        """Case 14 (CIN-1.5, CIN-1.6): only `spec/reference/error-codes.md`, an entry without
        check names, runs every check."""
        self.assertEqual(decide(["spec/reference/error-codes.md"]), EVERY_PULL_REQUEST_CHECK)

    def cin_1_6_named_entry_runs_only_its_checks(self):
        """Case 21 (CIN-1.5, CIN-1.6): `spec/roadmap.md` and `spec/INDEX.md`, listed with
        `spec/INDEX.md conformance`, run `conformance`; the other code checks are skipped."""
        self.assertEqual(
            changes.checks_to_run(
                "pull_request",
                [SPECIFICATION_ONLY, "spec/INDEX.md"],
                pull_request.read_scope(),
                changes.parse_code_reads("spec/INDEX.md conformance\n"),
            ),
            frozenset({"conformance"}),
        )

    def cin_1_6_index_runs_only_the_checks_that_read_it(self):
        """Case 21 with the real list: `spec/INDEX.md` runs the checks named on its line."""
        self.assertEqual(decide([SPECIFICATION_ONLY, "spec/INDEX.md"]), frozenset({"conformance"}))

    def cin_1_6_named_entries_add_their_checks(self):
        """Two changed entries with names run the checks of both."""
        reads = changes.parse_code_reads("spec/a.md conformance\nspec/b/ test lint\n")
        self.assertEqual(
            changes.checks_to_run("pull_request", ["spec/a.md", "spec/b/c.md"], ("spec/",), reads),
            frozenset({"conformance", "test", "lint"}),
        )

    def cin_1_6_named_and_unnamed_entries_run_every_check(self):
        """A changed entry without names runs every check, whatever the other entries name."""
        reads = changes.parse_code_reads("spec/a.md conformance\nspec/b.md\n")
        self.assertEqual(
            changes.checks_to_run("pull_request", ["spec/a.md", "spec/b.md"], ("spec/",), reads),
            EVERY_PULL_REQUEST_CHECK,
        )

    def cin_1_6_directory_read_by_code_runs_every_check(self):
        """A file below a listed directory, `spec/contracts/`, runs every check."""
        changed = [SPECIFICATION_ONLY, "spec/contracts/schemas/error.schema.json"]
        self.assertEqual(decide(changed), EVERY_PULL_REQUEST_CHECK)

    def cin_1_5_specification_and_code_runs_every_check(self):
        """Case 15: a pull request that changes `spec/roadmap.md` and one code file runs all."""
        changed = ["crates/accipiter-core/src/lib.rs", SPECIFICATION_ONLY]
        self.assertEqual(decide(changed), EVERY_PULL_REQUEST_CHECK)

    def cin_1_6_named_entry_and_code_runs_every_check(self):
        """A named entry and a file outside the specification scope run every check."""
        changed = ["crates/accipiter-core/src/lib.rs", "spec/INDEX.md"]
        self.assertEqual(decide(changed), EVERY_PULL_REQUEST_CHECK)

    def cin_1_7_pull_request_never_runs_platforms(self):
        """Case 22 (CIN-1.7): a pull request that changes code runs the Linux checks and skips
        `platforms`."""
        running = decide(["crates/accipiter-core/src/lib.rs"])
        self.assertNotIn("platforms", running)
        self.assertTrue(set(QUICK_CHECKS) <= running)

    def cin_1_13_push_to_main_runs_platforms_and_coverage(self):
        """Cases 17 and 23: a push to `main` runs `platforms` and `coverage` of `ci.yml`; the
        other checks of `ci.yml` do not run, those that compile Rust only write a missing
        cache (case 25); the checks of the other workflows run."""
        decided = changes.on_main("push", "refs/heads/main")
        self.assertEqual(decided["platforms"], "true")
        self.assertEqual(decided["coverage"], "true")
        for check in ("lint", "test", "fidelity", "identity-providers", "object-storage"):
            self.assertEqual(decided[check], "cache", check)
        for check in ("format", "unsafe", "size", "dependencies", "dependency-graph"):
            self.assertEqual(decided[check], "false", check)
        for check in ("boundaries", "conformance", "error-registry", "openapi"):
            self.assertEqual(decided[check], "true", check)
        self.assertEqual(set(decided), EVERY_CHECK)

    def cin_4_3_a_tag_and_other_branches_run_every_check(self):
        """Case 27: the release workflow on a tag calls `ci.yml`, which then runs every check;
        only a push to `main` follows CIN-1.13."""
        self.assertIsNone(changes.on_main("push", "refs/tags/v0.6.0"))
        self.assertIsNone(changes.on_main("pull_request", "refs/heads/main"))
        self.assertEqual(decide([], "push"), EVERY_CHECK)

    def cin_1_5_schedule_runs_every_check(self):
        """A scheduled run runs every check."""
        self.assertEqual(decide([], event_name="schedule"), EVERY_CHECK)

    def cin_1_5_empty_pull_request_runs_every_check(self):
        """A pull request with no changed file is not specification-only: all but `platforms`."""
        self.assertEqual(decide([]), EVERY_PULL_REQUEST_CHECK)

    def cin_1_6_list_names_the_files_code_reads(self):
        """The list holds at least the files that the issue of CIN-1.6 names."""
        entries = changes.entries(changes.read_code_reads())
        for path in (
            "spec/behavior/errors.md",
            "spec/reference/error-codes.md",
            "spec/reference/configuration.md",
            "spec/doors/api/openapi.yaml",
            "spec/contracts/",
            "spec/INDEX.md",
        ):
            self.assertTrue(pull_request.covered(path, entries), path)


class CheckNameTests(unittest.TestCase):
    """The check names of the list are code checks (CIN-1.6)."""

    def cin_1_6_entry_with_names_is_parsed(self):
        """An entry may be followed by check names, separated by spaces."""
        self.assertEqual(
            changes.parse_code_reads("# comment\n\nspec/INDEX.md conformance test\nspec/x/\n"),
            (
                changes.CodeRead("spec/INDEX.md", ("conformance", "test")),
                changes.CodeRead("spec/x/", ()),
            ),
        )

    def cin_1_6_unknown_check_name_fails(self):
        """A name that is not a code check of CIN-1.5 fails, naming the entry and the name."""
        reads = changes.parse_code_reads("spec/INDEX.md conformance rule-coverage\n")
        self.assertEqual(
            changes.unknown_checks(reads),
            ["CIN-1.6: spec/INDEX.md names 'rule-coverage', which is not a code check of CIN-1.5"],
        )

    def cin_1_6_list_names_only_code_checks(self):
        """Every check name of `.github/code-reads-spec.txt` is a code check of CIN-1.5."""
        self.assertEqual(changes.unknown_checks(changes.read_code_reads()), [])

    def cin_1_5_every_check_of_a_workflow_has_an_output(self):
        """Every code check job is a check of the decision, so it gets an output."""
        for name, checks in WORKFLOW_CHECKS.items():
            for check in checks:
                self.assertIn(check, changes.CODE_CHECKS, f"{name} {check}")


class OutputTests(unittest.TestCase):
    """The `changes` job writes one decision per code check to the step outputs."""

    def run_main(self, environment):
        """Run the `changes` job with an environment and return what it wrote."""
        with tempfile.TemporaryDirectory() as directory:
            output = os.path.join(directory, "output")
            environment = {**environment, "GITHUB_OUTPUT": output}
            with mock.patch.dict(os.environ, environment), mock.patch("builtins.print"):
                self.assertEqual(changes.main(), 0)
            with open(output, encoding="utf-8") as file:
                return file.read()

    def cin_1_5_push_writes_every_check_true(self):
        """A push of a tag writes `<check>=true` for every code check without reading the
        history."""
        expected = "".join(f"{check}=true\n" for check in changes.CODE_CHECKS)
        environment = {"GITHUB_EVENT_NAME": "push", "GITHUB_REF": "refs/tags/v0.6.0"}
        self.assertEqual(self.run_main(environment), expected)

    def cin_1_13_push_to_main_writes_true_false_or_cache(self):
        """A push to `main` writes the decision of CIN-1.13, one line per code check."""
        environment = {"GITHUB_EVENT_NAME": "push", "GITHUB_REF": "refs/heads/main"}
        lines = self.run_main(environment).splitlines()
        self.assertEqual([line.split("=")[0] for line in lines], list(changes.CODE_CHECKS))
        self.assertIn("platforms=true", lines)
        self.assertIn("test=cache", lines)
        self.assertIn("format=false", lines)

    def cin_1_6_pull_request_writes_one_decision_per_check(self):
        """A pull request writes `true` for the checks that run and `false` for the others."""
        with mock.patch.object(changes, "decide", return_value=frozenset({"conformance"})):
            written = self.run_main({"GITHUB_EVENT_NAME": "pull_request"})
        lines = written.splitlines()
        self.assertEqual([line.split("=")[0] for line in lines], list(changes.CODE_CHECKS))
        self.assertIn("conformance=true", lines)
        self.assertIn("lint=false", lines)
        self.assertEqual(sum(line.endswith("=true") for line in lines), 1)


class WorkflowOrderTests(unittest.TestCase):
    """The workflows skip code checks by a job-level `if:` and run the matrix after Linux."""

    def cin_1_5_every_code_check_depends_on_its_own_decision(self):
        """Every code check job needs `changes` and is skipped by the output of its own check,
        never by paths (CIN-1.5, CIN-1.6)."""
        for name, job_checks in CODE_CHECK_JOBS.items():
            parsed = jobs(name)
            self.assertIn("changes", parsed, name)
            for job, checks in job_checks.items():
                self.assertIn("changes", parsed[job]["needs"], f"{name} {job}")
                decision = decision_of(checks)
                if job in MATRIX_JOBS.get(name, ()):
                    self.assertIsNone(parsed[job]["if"], f"{name} {job}")
                    for condition in step_conditions(name, job):
                        self.assertTrue(condition.startswith(decision), f"{name} {job}")
                else:
                    self.assertEqual(parsed[job]["if"], decision, f"{name} {job}")
                if len(checks) > 1:
                    self.assertEqual(matrix_checks(name, job), checks, f"{name} {job}")
            self.assertFalse(path_filtered(name), name)

    def cin_1_6_decision_job_gives_one_output_per_check(self):
        """The `changes` job of each workflow gives exactly one output per check it decides."""
        for name, checks in WORKFLOW_CHECKS.items():
            self.assertEqual(
                decision_outputs(name),
                {check: f"${{{{ steps.decide.outputs.{check} }}}}" for check in checks},
                name,
            )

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
