"""Unit tests of the workflow checks: pins (CIN-1.3, continuous-integration.md case 3), superseded
runs (CIN-1.4, cases 12 and 20), caches and time limits (CIN-1.8, cases 19 and 24)."""
import pathlib
import re
import tempfile
import unittest

import check_workflows
import workspace
from fixtures import fixture

WORKFLOWS = workspace.REPOSITORY_ROOT / ".github" / "workflows"
# `a && <falsy> || b` always gives `b` in GitHub expressions: 0, '' and false are falsy.
FALSY_AND_OR = re.compile(r"&&\s*(?:0|''|false|null)\s*\|\|")
DECISION_IF = re.compile(r"^    if: .*needs\.changes\.outputs")
MATRIX = re.compile(r"^      matrix:")
DEPENDENCY_CACHE = re.compile(r"^\s+uses: Swatinem/rust-cache@")
# The jobs that compile Rust, per workflow: each caches its compiled third-party dependencies.
COMPILING_JOBS = {
    "ci.yml": ("quick", "checks", "platforms", "identity-providers", "object-storage"),
    "conformance.yml": ("checks",),
    "contracts.yml": ("contracts",),
    "openapi.yml": ("openapi",),
}


class WorkflowPinTests(unittest.TestCase):
    """Every action of every workflow is pinned by a full commit hash."""

    def cin_1_3_action_pinned_by_tag_fails(self):
        """An action referenced by tag instead of hash fails."""
        self.assertEqual(
            check_workflows.violations(fixture("workflows", "tag")),
            ["CIN-1.3: build.yml:13 uses actions/checkout@v7, not pinned by a full commit hash"],
        )

    def cin_1_3_action_pinned_by_short_hash_fails(self):
        """An action referenced by an abbreviated hash fails."""
        self.assertEqual(
            check_workflows.violations(fixture("workflows", "short-hash")),
            ["CIN-1.3: build.yml:13 uses actions/checkout@3d3c42e, not pinned by a full commit hash"],
        )

    def cin_1_3_action_pinned_by_full_hash_passes(self):
        """Actions referenced by a full 40-character hash pass, quoted or not."""
        self.assertEqual(check_workflows.violations(fixture("workflows", "full-hash")), [])

    def cin_1_3_cin_4_3_a_job_calling_a_workflow_of_the_same_directory_passes(self):
        """A job that calls `./.github/workflows/<file>` needs no hash and no time limit; a local
        action in a step still fails."""
        calling = (
            "name: release\non:\n  push:\n    tags:\n      - \"v*\"\njobs:\n"
            "  checks:\n    name: checks\n    uses: ./.github/workflows/ci.yml\n"
        )
        local_step = calling.replace(
            "    uses: ./.github/workflows/ci.yml\n",
            "    runs-on: ubuntu-24.04\n    timeout-minutes: 5\n    steps:\n"
            "      - uses: ./.github/actions/setup\n",
        )
        for text, expected in [
            (calling, []),
            (local_step, ["CIN-1.3: release.yml:12 uses ./.github/actions/setup, "
                          "not pinned by a full commit hash"]),
        ]:
            with tempfile.TemporaryDirectory() as directory:
                pathlib.Path(directory, "release.yml").write_text(text, encoding="utf-8")
                self.assertEqual(check_workflows.violations(pathlib.Path(directory)), expected)

    def cin_1_3_real_workflows_pass(self):
        """Every workflow of this repository pins its actions by full hash."""
        workflows = workspace.REPOSITORY_ROOT / ".github" / "workflows"
        self.assertTrue(check_workflows.workflow_files(workflows))
        self.assertEqual(check_workflows.unpinned_actions(workflows), [])


class BuildDirectoryCacheTests(unittest.TestCase):
    """No cache step of any workflow keeps the build directory `target`."""

    def cin_1_8_cached_target_fails(self):
        """A cache step whose paths include `target`, in a block or inline, fails."""
        self.assertEqual(
            check_workflows.violations(fixture("workflows", "cached-target")),
            [
                "CIN-1.8: build.yml:18 caches the build directory target, "
                "whose stale artifacts cargo can take as fresh",
                "CIN-1.8: build.yml:23 caches the build directory "
                "${{ github.workspace }}/target/debug, "
                "whose stale artifacts cargo can take as fresh",
            ],
        )

    def cin_1_8_cached_registry_passes(self):
        """Caching only the cargo registry and git databases passes; other actions are ignored."""
        self.assertEqual(check_workflows.violations(fixture("workflows", "cached-registry")), [])

    def cin_1_8_real_workflows_cache_no_target(self):
        """No workflow of this repository caches the build directory."""
        workflows = workspace.REPOSITORY_ROOT / ".github" / "workflows"
        self.assertEqual(check_workflows.cached_build_directories(workflows), [])

    def cin_1_8_cache_key_without_lock_file_or_tool_version_fails(self):
        """A cache key that calls no `hashFiles` and names no tool version fails."""
        self.assertEqual(
            check_workflows.violations(fixture("workflows", "unversioned-key")),
            [
                "CIN-1.8: build.yml:17 cache key registry-${{ runner.os }} "
                "depends on no lock file or tool version"
            ],
        )

    def cin_1_8_real_workflows_key_caches_by_version(self):
        """Every cache of this repository is keyed by lock files or tool versions."""
        workflows = workspace.REPOSITORY_ROOT / ".github" / "workflows"
        self.assertEqual(check_workflows.unversioned_cache_keys(workflows), [])


class DependencyCacheTests(unittest.TestCase):
    """The compiled third-party dependencies are cached, written only on `main` (CIN-1.8)."""

    def cin_1_8_dependency_cache_written_only_on_main_passes(self):
        """Case 24: a dependency cache saved only on `main` and without workspace crates passes."""
        self.assertEqual(check_workflows.violations(fixture("workflows", "dependency-cache-main")), [])

    def cin_1_8_dependency_cache_written_by_pull_request_fails(self):
        """Case 24: a dependency cache that a pull request can write fails."""
        self.assertEqual(
            check_workflows.violations(fixture("workflows", "dependency-cache-pull-request")),
            [
                "CIN-1.8: build.yml:14 writes the dependency cache outside main; "
                "save-if must be ${{ github.ref == 'refs/heads/main' }}"
            ],
        )

    def cin_1_8_dependency_cache_of_workspace_crates_fails(self):
        """Case 24: a dependency cache that keeps the crates of the workspace fails."""
        self.assertEqual(
            check_workflows.violations(fixture("workflows", "dependency-cache-workspace")),
            ["CIN-1.8: build.yml:17 caches the crates of the workspace"],
        )

    def cin_1_8_real_workflows_write_dependency_caches_only_on_main(self):
        """No pull request of this repository writes a dependency cache."""
        self.assertEqual(check_workflows.dependency_cache_writes(WORKFLOWS), [])

    def cin_1_8_every_compiling_job_caches_its_dependencies(self):
        """Every job that compiles Rust restores the compiled third-party dependencies."""
        for name, job_names in COMPILING_JOBS.items():
            lines = (WORKFLOWS / name).read_text(encoding="utf-8").splitlines()
            blocks = {job: block for job, _, block in check_workflows.job_blocks(lines)}
            for job in job_names:
                cached = any(DEPENDENCY_CACHE.match(line) for line in blocks[job])
                self.assertTrue(cached, f"{name} {job}")


class TimeLimitTests(unittest.TestCase):
    """Every job of every workflow has `timeout-minutes`."""

    def cin_1_8_job_without_time_limit_fails(self):
        """Case 19: a job without `timeout-minutes` fails, naming the job."""
        self.assertEqual(
            check_workflows.violations(fixture("workflows", "no-timeout")),
            ["CIN-1.8: build.yml:14 job unlimited has no timeout-minutes"],
        )

    def cin_1_8_real_workflows_limit_every_job(self):
        """Every job of this repository has a time limit."""
        workflows = workspace.REPOSITORY_ROOT / ".github" / "workflows"
        self.assertEqual(check_workflows.missing_time_limits(workflows), [])


class SupersededRunTests(unittest.TestCase):
    """Pull requests cancel superseded runs; `main`, tags and schedules never do."""

    def cin_1_4_pull_request_workflow_without_concurrency_fails(self):
        """Case 12: a workflow on `pull_request` without concurrency fails."""
        self.assertEqual(
            check_workflows.violations(fixture("workflows", "ungrouped")),
            ["CIN-1.4: build.yml runs on pull_request without concurrency"],
        )

    def cin_1_4_push_to_main_cancelled_in_progress_fails(self):
        """Case 20: a workflow that also runs on `push` and cancels every run fails."""
        self.assertEqual(
            check_workflows.violations(fixture("workflows", "cancelled-push")),
            [
                "CIN-1.4: build.yml has cancel-in-progress true, "
                "expected ${{ github.event_name == 'pull_request' }}"
            ],
        )

    def cin_1_4_grouped_tag_workflow_fails(self):
        """A workflow that only a tag triggers is not grouped."""
        self.assertEqual(
            check_workflows.violations(fixture("workflows", "grouped-tag")),
            ["CIN-1.4: release.yml groups runs that no pull request triggers"],
        )

    def cin_1_4_concurrency_by_pull_request_passes(self):
        """A pull-request workflow keyed by workflow and pull request that cancels passes."""
        self.assertEqual(check_workflows.superseded_runs(fixture("workflows", "full-hash")), [])

    def cin_1_4_real_workflows_cancel_superseded_runs(self):
        """Cases 12 and 20: every workflow of this repository follows CIN-1.4."""
        workflows = workspace.REPOSITORY_ROOT / ".github" / "workflows"
        self.assertEqual(check_workflows.superseded_runs(workflows), [])


class DecisionJobTests(unittest.TestCase):
    """The jobs of the decision of CIN-1.5 work as written on GitHub."""

    def cin_1_5_no_expression_picks_a_falsy_value(self):
        """No workflow writes `cond && 0 || 1`, which always gives 1 (a shallow `changes` clone)."""
        for path in check_workflows.workflow_files(WORKFLOWS):
            for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
                self.assertIsNone(FALSY_AND_OR.search(line), f"{path.name}:{number}")

    def cin_1_5_no_matrix_job_is_skipped_at_job_level(self):
        """A matrix job skipped by a job-level `if:` never reports the names of its variants."""
        for path in check_workflows.workflow_files(WORKFLOWS):
            lines = path.read_text(encoding="utf-8").splitlines()
            for name, _, block in check_workflows.job_blocks(lines):
                if any(MATRIX.match(line) for line in block):
                    skipped = any(DECISION_IF.match(line) for line in block)
                    self.assertFalse(skipped, f"{path.name} {name}")


class PlatformTestStepTests(unittest.TestCase):
    """One run of the platforms lists every failing test (CIN-1.7)."""

    def cin_1_7_platform_tests_run_after_a_failure_and_still_fail(self):
        """The step runs every test binary, and no `|| true` or `continue-on-error` hides a failure."""
        lines = (WORKFLOWS / "ci.yml").read_text(encoding="utf-8").splitlines()
        blocks = {name: block for name, _, block in check_workflows.job_blocks(lines)}
        step = "\n".join(blocks["platforms"]).split("      - name: Test\n")[1]
        step = step.split("      - name: ")[0]
        self.assertIn("cargo test --locked --all-targets --no-fail-fast 2>&1 |", step)
        self.assertNotIn("||", step)
        self.assertNotIn("continue-on-error", step)


class PackageTests(unittest.TestCase):
    """No workflow installs a package without the hash it must have (CIN-1.14)."""

    def found(self, command):
        """Return what the check says of a workflow whose step runs `command`."""
        with tempfile.TemporaryDirectory() as directory:
            path = pathlib.Path(directory) / "build.yml"
            path.write_text(f"jobs:\n  a:\n    steps:\n      - run: |\n          {command}\n",
                            encoding="utf-8")
            return check_workflows.unverified_packages(path.parent)

    def cin_1_14_a_python_package_without_its_hash_fails(self):
        for command in (
            'python3 -m pip install "jsonschema==4.26.0"',
            '"${RUNNER_TEMP}/venv/bin/pip" install --quiet jsonschema',
            "pip3 --quiet install -r scripts/ci/requirements.txt",
            "pip install --no-deps \\\n            jsonschema",
            "pipx install jsonschema",
            "uv pip install jsonschema",
        ):
            self.assertEqual(self.found(command), [
                "CIN-1.14: build.yml:5 installs Python packages without --require-hashes"], command)

    def cin_1_14_an_npm_package_outside_a_lock_file_fails(self):
        for command in ("npm install", "npm i -g a", "npx a", "npm exec a"):
            self.assertEqual(self.found(command), [
                "CIN-1.14: build.yml:5 installs npm packages without their lock file"], command)

    def cin_1_14_a_package_with_its_hash_passes(self):
        for command in (
            "pip install --require-hashes --no-deps -r scripts/ci/requirements.txt",
            "pip install --no-deps \\\n            --require-hashes -r a.txt",
            "npm ci --ignore-scripts",
            "# pip install jsonschema",
            "cargo install --locked just",
        ):
            self.assertEqual(self.found(command), [], command)

    def cin_1_14_no_workflow_of_the_repository_installs_one_without_it(self):
        self.assertEqual(check_workflows.unverified_packages(WORKFLOWS), [])


if __name__ == "__main__":
    unittest.main()
