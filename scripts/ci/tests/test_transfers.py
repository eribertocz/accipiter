"""Tests of what a release tries again when the network fails (CIN-4.3a): moving an artifact
between jobs and downloading the locked dependencies, at most three times, and nothing that checks
something (CIN-3.3). Nothing is downloaded: the steps of the workflows are read and walked as
GitHub would run them.
"""
import re
import subprocess
import unittest
from unittest import mock

import build
import check_workflows
import workspace

WORKFLOWS = workspace.REPOSITORY_ROOT / ".github" / "workflows"
TRANSFER = re.compile(r"^actions/(?:up|down)load-artifact@")
KEY = re.compile(r"^(?:        |      - )(?P<key>[a-z-]+): ?(?P<value>.*)$")
FAILED = re.compile(r"steps\.(?P<step>[a-z0-9-]+)\.outcome == 'failure'")
WAIT = re.compile(r"^sleep \d+$")
SUCCESS, FAILURE, SKIPPED = "success", "failure", "skipped"


def steps(block):
    """Return the steps of a job as `{key: value}`, and `inputs`, the lines under `with:`."""
    found = []
    for line in block:
        if line.startswith("      - "):
            found.append({"inputs": []})
        key = KEY.match(line)
        if found and key:
            found[-1][key.group("key")] = key.group("value")
        elif found and line.startswith("          "):
            found[-1]["inputs"].append(line.strip())
    return found


def every_job():
    """Return `(workflow and job, steps)` for every job of every workflow."""
    for path in check_workflows.workflow_files(WORKFLOWS):
        lines = path.read_text(encoding="utf-8").splitlines()
        for name, _, block in check_workflows.job_blocks(lines):
            yield f"{path.name} {name}", steps(block)


def transfers():
    """Return `(workflow and job, the steps from one transfer to its last try)` for each transfer:
    the try, a wait, the second try, a wait and the third try."""
    for name, listed in every_job():
        for index, step in enumerate(listed):
            is_transfer = TRANSFER.match(step.get("uses", ""))
            if is_transfer and not FAILED.search(step.get("if", "")):
                yield name, listed[index:index + 5]


def walk(tries, results):
    """Run the steps `tries` as GitHub does, with the `results` of the transfers in order; return
    the outcomes of the steps, and whether the job goes on after them."""
    results, outcomes, listed = iter(results), {}, []
    for step in tries:
        condition = FAILED.search(step.get("if", ""))
        if condition and outcomes.get(condition.group("step")) != FAILURE:
            outcome = SKIPPED
        else:
            outcome = next(results) if "uses" in step else SUCCESS
        listed.append(outcome)
        outcomes[step.get("id")] = outcome
        if outcome == FAILURE and step.get("continue-on-error") != "true":
            return listed, False
    return listed, True


class ArtifactTests(unittest.TestCase):
    """The uploads and downloads of every workflow."""

    def cin_4_3a_every_transfer_has_three_tries_of_the_same(self):
        """Both waits and the three tries, with the same action and the same inputs."""
        found = list(transfers())
        self.assertEqual({name.split()[0] for name, _ in found},
                         {"ci.yml", "delivery.yml", "load.yml", "mutants.yml", "release.yml"})
        for name, tries in found:
            self.assertEqual([bool(WAIT.match(step.get("run", ""))) for step in tries],
                             [False, True, False, True, False], name)
            first, second, third = tries[::2]
            self.assertEqual({step["uses"] for step in (first, second, third)}, {first["uses"]})
            anchor = first["with"].removeprefix("&")
            self.assertEqual([second["with"], third["with"]], [f"*{anchor}"] * 2, name)
            # A try that failed may have left an artifact of that name.
            self.assertEqual("overwrite: true" in first["inputs"],
                             "actions/upload" in first["uses"], name)

    def cin_4_3a_two_failures_and_a_success_pass(self):
        """The job goes on after a success at any try, and tries no more."""
        for name, tries in transfers():
            for results, expected in (
                ([SUCCESS], [SUCCESS, SKIPPED, SKIPPED, SKIPPED, SKIPPED]),
                ([FAILURE, SUCCESS], [FAILURE, SUCCESS, SUCCESS, SKIPPED, SKIPPED]),
                ([FAILURE, FAILURE, SUCCESS], [FAILURE, SUCCESS, FAILURE, SUCCESS, SUCCESS]),
            ):
                self.assertEqual(walk(tries, results), (expected, True), name)

    def cin_4_3a_three_failures_stop_the_job(self):
        """The third failure is the one the job ends with."""
        for name, tries in transfers():
            listed, goes_on = walk(tries, [FAILURE] * 3)
            self.assertEqual((listed[-1], goes_on), (FAILURE, False), name)

    def cin_3_3_nothing_else_is_tried_again(self):
        """No other step goes on after a failure or runs because of one of a transfer."""
        for name, listed in every_job():
            for step in listed:
                if TRANSFER.match(step.get("uses", "")):
                    continue
                self.assertNotIn("continue-on-error", step, name)
                if FAILED.search(step.get("if", "")):
                    self.assertRegex(step["run"], WAIT, name)


class DependencyTests(unittest.TestCase):
    """`cargo fetch` of the build of a release."""

    def setUp(self):
        self.pauses = []
        waiting = mock.patch("attempts.time.sleep", self.pauses.append)
        waiting.start()
        self.addCleanup(waiting.stop)

    def cin_4_3a_a_fetch_that_fails_twice_passes_at_the_third_try(self):
        failed = subprocess.CalledProcessError(101, "cargo")
        run = mock.Mock(side_effect=[failed, failed, None])
        build.fetch_dependencies(run)
        self.assertEqual(run.call_count, 3)
        self.assertEqual(len(self.pauses), 2)
        self.assertEqual({call.args[0][1] for call in run.call_args_list}, {"fetch"})

    def cin_4_3a_a_fetch_that_fails_three_times_stops_with_the_last_error(self):
        errors = [subprocess.CalledProcessError(code, "cargo") for code in (101, 102, 103)]
        run = mock.Mock(side_effect=errors)
        with self.assertRaises(subprocess.CalledProcessError) as raised:
            build.fetch_dependencies(run)
        self.assertIs(raised.exception, errors[-1])

    def cin_3_3_the_build_itself_is_not_tried_again(self):
        """Only the fetch is: the first failure of the compiler stops the build."""
        run = mock.Mock(side_effect=[None, subprocess.CalledProcessError(101, "cargo")])
        with self.assertRaises(subprocess.CalledProcessError):
            build.build(build.platforms.platform("macos-arm64"), None, run)
        self.assertEqual(run.call_count, 2)


if __name__ == "__main__":
    unittest.main()
