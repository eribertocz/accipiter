"""Unit tests of the release tag verification (CIN-4.2, CIN-4.3 step 1, CFS-4.5)."""
import contextlib
import io
import unittest

import check_release_tag
from fixtures import fixture

CLOSED = fixture("release", "closed")
OPEN = fixture("release", "open")
COMMIT = "0123456789abcdef0123456789abcdef01234567"
OWN_SUITE = 900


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

    def cin_4_3_unfinished_check_run_fails(self):
        """A running or a cancelled check run fails."""
        runs = [
            check_run("test", None, status="in_progress"),
            check_run("lint", "cancelled"),
            check_run("format", "success"),
        ]
        self.assertEqual(
            problems(check_runs=runs),
            [
                f"CIN-4.3: check run 'lint' on {COMMIT} is cancelled",
                f"CIN-4.3: check run 'test' on {COMMIT} is in_progress",
            ],
        )

    def cin_1_13_a_check_skipped_on_main_keeps_the_push_run_green(self):
        """The checks that a push to `main` does not run end skipped: the run is green; a run
        where every check was skipped is not."""
        runs = [check_run("lint", "skipped"), check_run("platforms (macos-arm64)", "success")]
        self.assertEqual(problems(check_runs=runs), [])
        self.assertEqual(
            problems(check_runs=[check_run("lint", "skipped")]),
            [f"CIN-4.3: commit {COMMIT} has no check run"],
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


if __name__ == "__main__":
    unittest.main()
