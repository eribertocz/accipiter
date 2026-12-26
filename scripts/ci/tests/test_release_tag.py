"""Unit tests of the release tag verification (CIN-4.2, CIN-4.3 step 1, CFS-4.5)."""
import contextlib
import io
import json
import unittest

import check_release_tag
from fixtures import fixture

CLOSED = fixture("release", "closed")
OPEN = fixture("release", "open")
COMMIT = "0123456789abcdef0123456789abcdef01234567"
OWN_SUITE = 900
# The check runs of 5b9baa0 when the tag `v0.6.0` failed, as the API returned them, reduced to
# their names, conclusions and suites, and the suite of that release run.
REAL_CHECK_RUNS = fixture("release-tag", "check-runs-v0.6.0.json")
REAL_RELEASE_SUITE = 138751998035


def check_run(name, conclusion, suite=1, status="completed"):
    """An invented check run of the tagged commit."""
    return {"name": name, "status": status, "conclusion": conclusion, "check_suite": {"id": suite}}


def facts(compare_status="identical", check_runs=None):
    """Invented facts about the tagged commit: on `main`, every check green by default."""
    runs = [check_run("format", "success"), check_run("lint", "success")]
    return {
        "compare_status": compare_status,
        "check_runs": runs if check_runs is None else check_runs,
        "own_check_suite": OWN_SUITE,
    }


def problems(tag="v0.3.0", root=CLOSED, **kwargs):
    """Verify an invented release, without printing the coverage report."""
    with contextlib.redirect_stdout(io.StringIO()):
        return check_release_tag.problems(tag, COMMIT, facts(**kwargs), root)


class ReleaseTagTests(unittest.TestCase):
    """Cases 4 and 5 of continuous-integration.md, and the green checks of CIN-4.2."""

    def cin_4_3_green_tag_on_main_passes(self):
        """A tag on `main` that matches the version, with every check green, passes."""
        self.assertEqual(problems(), [])

    def cin_4_3_main_ahead_of_tagged_commit_passes(self):
        """A commit that `main` has moved past is still on `main`."""
        self.assertEqual(problems(compare_status="ahead"), [])

    def cin_4_3_tag_not_on_main_fails(self):
        """Case 4: a tag on a commit that is not on `main` fails."""
        for status in ("diverged", "behind"):
            self.assertEqual(
                problems(compare_status=status), [f"CIN-4.3: commit {COMMIT} is not on main"]
            )

    def cin_4_3_tag_differs_from_cargo_version_fails(self):
        """Case 5: tag `v0.3.1` with `Cargo.toml` at `0.3.0` fails."""
        self.assertEqual(
            problems(tag="v0.3.1"),
            ["CIN-4.3: tag v0.3.1 does not match the workspace version 0.3.0 (v0.3.0)"],
        )

    def cin_4_3_red_check_run_fails(self):
        """A check run of the commit that failed makes the release fail."""
        runs = [check_run("format", "success"), check_run("test", "failure")]
        self.assertEqual(
            problems(check_runs=runs), [f"CIN-4.3: check run 'test' on {COMMIT} is failure"]
        )

    def cin_4_3_unfinished_or_skipped_check_run_fails(self):
        """Only `success` counts: a running or a skipped check run fails."""
        runs = [check_run("test", None, status="in_progress"), check_run("lint", "skipped")]
        self.assertEqual(
            problems(check_runs=runs),
            [
                f"CIN-4.3: check run 'lint' on {COMMIT} is skipped",
                f"CIN-4.3: check run 'test' on {COMMIT} is in_progress",
            ],
        )

    def cin_4_3_check_runs_of_a_real_push_to_main_pass(self):
        """The commit of `v0.6.0`: every check green, and one skipped by design."""
        runs = json.loads(REAL_CHECK_RUNS.read_text(encoding="utf-8"))["check_runs"]
        self.assertEqual(
            check_release_tag.check_run_problems(COMMIT, runs, REAL_RELEASE_SUITE), []
        )

    def cin_4_3_release_only_job_passes_skipped_or_green_only(self):
        """A job that only the release runs may be skipped; any other conclusion fails."""
        name = check_release_tag.RELEASE_ONLY_JOBS[0]
        for conclusion in ("skipped", "success"):
            self.assertEqual(problems(check_runs=[check_run(name, conclusion)]), [])
        for conclusion in ("failure", "cancelled", "neutral", "timed_out"):
            self.assertEqual(
                problems(check_runs=[check_run(name, conclusion)]),
                [f"CIN-4.3: check run '{name}' on {COMMIT} is {conclusion}"],
            )

    def cin_4_3_green_load_and_chaos_with_skipped_reports_pass(self):
        """Their `report` runs only after a failure, so a green run leaves it skipped."""
        runs = [check_run("load", "success", 2), check_run("report", "skipped", 2),
                check_run("chaos", "success", 3), check_run("report", "skipped", 3)]
        self.assertEqual(problems(check_runs=runs), [])

    def cin_4_3_red_load_or_chaos_fails_whatever_its_report_did(self):
        """The report of a failure never hides it."""
        for name in ("load", "chaos"):
            for conclusion in ("failure", "cancelled", "timed_out", "skipped"):
                for report in ("success", "skipped"):
                    with self.subTest(name=name, conclusion=conclusion, report=report):
                        runs = [check_run(name, conclusion), check_run("report", report)]
                        self.assertEqual(
                            problems(check_runs=runs),
                            [f"CIN-4.3: check run '{name}' on {COMMIT} is {conclusion}"],
                        )

    def cin_4_3_red_failure_only_job_fails(self):
        """A job that runs only after a failure may be skipped or green, nothing else."""
        for name in check_release_tag.FAILURE_ONLY_JOBS:
            for conclusion in ("failure", "cancelled"):
                self.assertEqual(
                    problems(check_runs=[check_run(name, conclusion)]),
                    [f"CIN-4.3: check run '{name}' on {COMMIT} is {conclusion}"],
                )

    def cin_4_3_own_release_runs_are_not_counted(self):
        """The running jobs of the release workflow itself do not block it."""
        runs = [check_run("format", "success"), check_run("verify", None, OWN_SUITE, "in_progress")]
        self.assertEqual(problems(check_runs=runs), [])

    def cin_4_3_commit_without_check_runs_fails(self):
        """A commit on which no check ran has no green gates."""
        self.assertEqual(
            problems(check_runs=[check_run("verify", None, OWN_SUITE, "in_progress")]),
            [f"CIN-4.3: commit {COMMIT} has no check run"],
        )

    def cfs_4_5_uncovered_rule_blocks_the_release(self):
        """A rule of the scope without case or test makes the release fail."""
        self.assertEqual(
            problems(root=OPEN),
            [
                "CFS-4.5: rule-coverage --release failed",
                "CFS-3.1: ZZZ-1.1 of 0.3.0 has neither a case nor a test",
            ],
        )

    def cin_4_3_check_runs_are_read_page_by_page(self):
        """Every page of check runs is read until the total is reached."""
        pages = {
            1: {"total_count": 101, "check_runs": [check_run("a", "success")] * 100},
            2: {"total_count": 101, "check_runs": [check_run("b", "failure")]},
        }

        def fetch(path):
            return pages[int(path.rsplit("page=", 1)[1])]

        self.assertEqual(len(check_release_tag.fetch_check_runs(COMMIT, fetch)), 101)

    def cin_4_3_main_reads_the_api_and_fails_off_main(self):
        """The entry point reads the facts through the API and fails on a commit off `main`."""
        documents = {
            f"compare/{COMMIT}...main": {"status": "diverged"},
            "actions/runs/7": {"check_suite_id": OWN_SUITE},
        }

        def fetch(path):
            if path.startswith(f"commits/{COMMIT}/check-runs"):
                return {"total_count": 1, "check_runs": [check_run("format", "success")]}
            return documents[path]

        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            code = check_release_tag.main(
                ["--tag", "v0.3.0", "--commit", COMMIT, "--run", "7"], fetch, CLOSED
            )
        self.assertEqual(code, 1)
        self.assertEqual(
            output.getvalue().splitlines(),
            ["FAIL release-tag", f"CIN-4.3: commit {COMMIT} is not on main"],
        )

    def cin_4_3_usage_error(self):
        """Missing arguments are a usage error."""
        with contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(check_release_tag.main(["--tag", "v0.3.0"]), 2)


class FakeCommit:
    """A fake REST API and clock: each sleep moves the commit to its next state."""

    def __init__(self, *states):
        """Take the states `(check runs, unfinished workflow runs of other workflows)`."""
        self.states, self.now, self.sleeps = list(states), 0, 0

    def clock(self):
        """Return the invented time."""
        return self.now

    def sleep(self, seconds):
        """Pass the time and move to the next state, if there is one."""
        self.now += seconds
        self.sleeps += 1
        if len(self.states) > 1:
            self.states.pop(0)

    def fetch(self, path):
        """Answer one call of the API."""
        check_runs, unfinished = self.states[0]
        if path.startswith("compare/"):
            return {"status": "identical"}
        if path.startswith("commits/"):
            return {"total_count": len(check_runs), "check_runs": check_runs}
        if path.startswith("actions/runs?"):
            runs = [{"name": name, "workflow_id": 1, "status": "queued"} for name in unfinished]
            own = {"name": "delivery", "workflow_id": 2, "status": "pending"}
            return {"workflow_runs": [*runs, own, {"name": "ci", "workflow_id": 1,
                                                   "status": "completed"}]}
        return {"check_suite_id": OWN_SUITE, "workflow_id": 2}

    def wait(self):
        """Wait for the facts of the commit and return the problems of its check runs."""
        found = check_release_tag.wait_for_facts(COMMIT, "7", self.fetch, self.clock, self.sleep)
        return [
            *check_release_tag.check_run_problems(COMMIT, found["check_runs"], OWN_SUITE),
            *check_release_tag.unfinished_problems(COMMIT, found["unfinished_runs"]),
        ]


class RehearsalWaitTests(unittest.TestCase):
    """The rehearsal waits for the other checks of the commit (CIN-4.9)."""

    GREEN = check_run("format", "success")
    RUNNING = check_run("test", None, status="in_progress")
    OWN = check_run("verify", None, OWN_SUITE, "in_progress")

    def cin_4_9_rehearsal_waits_for_running_checks(self):
        """It goes on once every other check run has ended, and does not wait for its own."""
        commit = FakeCommit(([self.GREEN, self.RUNNING, self.OWN], ["ci"]),
                            ([self.GREEN, check_run("test", "success"), self.OWN], []))
        self.assertEqual((commit.wait(), commit.sleeps), ([], 1))

    def cin_4_9_rehearsal_waits_for_jobs_not_listed_yet(self):
        """Between two jobs no check run is unfinished, but the workflow run is."""
        commit = FakeCommit(([self.GREEN], ["ci"]), ([self.GREEN, self.RUNNING], ["ci"]),
                            ([self.GREEN, check_run("test", "failure")], []))
        self.assertEqual(commit.wait(), [f"CIN-4.3: check run 'test' on {COMMIT} is failure"])
        self.assertEqual(commit.sleeps, 2)

    def cin_4_9_rehearsal_fails_at_once_when_a_check_failed(self):
        """It does not wait for the rest once one check run failed."""
        commit = FakeCommit(([check_run("lint", "failure"), self.RUNNING], ["ci"]))
        self.assertIn(f"CIN-4.3: check run 'lint' on {COMMIT} is failure", commit.wait())
        self.assertEqual(commit.sleeps, 0)

    def cin_4_9_rehearsal_waits_for_load_and_chaos_beside_a_skipped_report(self):
        """The skipped `report` of one does not end the wait for the other."""
        for ended, running in (("load", "chaos"), ("chaos", "load")):
            with self.subTest(running=running):
                first = [check_run(ended, "success", 2), check_run("report", "skipped", 2)]
                commit = FakeCommit(
                    ([*first, check_run(running, None, 3, "in_progress")], [running]),
                    ([*first, check_run(running, "success", 3)], [running]),
                    ([*first, check_run(running, "success", 3),
                      check_run("report", "skipped", 3)], []),
                )
                self.assertEqual((commit.wait(), commit.sleeps), ([], 2))

    def cin_4_9_rehearsal_stops_at_once_when_load_or_chaos_failed(self):
        """A skipped `report` beside it changes nothing."""
        for name in ("load", "chaos"):
            commit = FakeCommit(([check_run(name, "failure"), check_run("report", "skipped"),
                                  self.RUNNING], ["ci"]))
            self.assertIn(f"CIN-4.3: check run '{name}' on {COMMIT} is failure", commit.wait())
            self.assertEqual(commit.sleeps, 0)

    def cin_4_9_rehearsal_stops_waiting_at_its_limit(self):
        """After 120 minutes, what has not finished fails."""
        commit = FakeCommit(([self.GREEN, self.RUNNING], ["ci"]))
        self.assertEqual(commit.wait(), [
            f"CIN-4.3: check run 'test' on {COMMIT} is in_progress",
            f"CIN-4.3: workflow run 'ci' on {COMMIT} has not finished",
        ])
        self.assertEqual(commit.now, 120 * 60)

    def cin_4_3_release_never_waits(self):
        """Without `--wait`, a running check fails at once; with it, a settled commit passes."""
        arguments = ["--tag", "v0.3.0", "--commit", COMMIT, "--run", "7"]
        with contextlib.redirect_stdout(io.StringIO()):
            running = FakeCommit(([self.GREEN, self.RUNNING], ["ci"]))
            self.assertEqual(check_release_tag.main(arguments, running.fetch, CLOSED), 1)
            green = FakeCommit(([self.GREEN], []))
            code = check_release_tag.main([*arguments, "--wait"], green.fetch, CLOSED)
        self.assertEqual(code, 0)


if __name__ == "__main__":
    unittest.main()
