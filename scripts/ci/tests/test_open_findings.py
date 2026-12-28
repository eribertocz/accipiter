"""Unit tests of the issues of the scheduled checks (CIN-2): nothing is sent to GitHub."""
import contextlib
import io
import json
import pathlib
import tempfile
import unittest
import urllib.error
from unittest import mock

import github_api
import open_findings

REPORT = json.dumps({"findings": [
    {"finding": "a user waited too much", "detail": "alice waited 90 turns"},
    {"finding": "a request without its receipt", "detail": "1 of them"},
]})
WORKFLOWS = pathlib.Path(__file__).resolve().parents[3] / ".github" / "workflows"
LOG = """running 3 tests
test aud_1_2_the_audit_log_is_down ... FAILED
test exd_1_5_a_worker_is_lost ... ok
test lim_9_2_the_source_is_down ... FAILED
test result: FAILED. 1 passed; 2 failed
"""


class OpenFindingsTests(unittest.TestCase):
    """Each finding has one open issue, and no more."""

    def setUp(self):
        pause = mock.patch("open_findings.time.sleep")
        pause.start()
        self.addCleanup(pause.stop)

    def run_program(self, content, already=()):
        """Read a file of `content` and open its issues; return the exit code and the issues."""
        with tempfile.TemporaryDirectory() as directory:
            file = pathlib.Path(directory) / "left"
            if content is not None:
                file.write_text(content, encoding="utf-8")
            with contextlib.redirect_stdout(io.StringIO()) as printed:
                self.assertEqual(open_findings.main(["read", str(file)]), 0)
        output = printed.getvalue()
        self.assertEqual(output.count("\n"), 1, "an output of a job is one line")
        return self.open_issues(output.strip().removeprefix("findings="), already)

    def open_issues(self, findings, already=()):
        """Open the issues of the output `findings`; return the exit code and the issues."""
        created = []
        issues = [{"title": title} for title in already]
        with mock.patch.dict("os.environ", {"FINDINGS": findings}):
            with contextlib.redirect_stdout(io.StringIO()):
                code = open_findings.main(
                    ["open", "load"],
                    fetch_json=lambda path: issues,
                    create_issue=lambda *issue: created.append(issue),
                )
        return code, created

    def cin_2_7_each_finding_of_the_report_opens_an_issue_for_the_specification(self):
        code, created = self.run_program(REPORT)
        self.assertEqual((code, len(created)), (0, 2))
        title, body, labels = created[0]
        self.assertEqual(
            title, "spec-defect: the scheduled check `load` found: a user waited too much"
        )
        self.assertIn("alice waited 90 turns", body)
        self.assertEqual(labels, ("spec", "spec-defect"))

    def cin_2_7_the_load_test_runs_every_saturday_and_on_demand(self):
        self.check_schedule("load", "23 4 * * 6")
        self.assertIn("\n  workflow_dispatch:\n", (WORKFLOWS / "load.yml").read_text("utf-8"))

    def tst_2_10a_the_report_is_kept_also_when_the_load_test_fails(self):
        text = (WORKFLOWS / "load.yml").read_text("utf-8")
        step = text.split("- name: Upload the report\n", 1)[1].split("- name:", 1)[0]
        self.assertIn("if: always()\n", step)
        self.assertIn("path: target/load/report.json\n", step)

    def cin_2_3_the_injected_failures_run_every_night(self):
        self.check_schedule("chaos", "7 6 * * *")

    def check_schedule(self, name, cron):
        """The workflow `name` runs its recipe at `cron`, and reports what it finds."""
        text = (WORKFLOWS / f"{name}.yml").read_text("utf-8")
        self.assertIn(f'- cron: "{cron}"\n', text)
        self.assertIn(f"run: just {name}\n", text)
        self.assertIn(f"scripts/ci/open_findings.py open {name}\n", text)

    def cin_2_3_each_test_that_failed_is_a_finding(self):
        _, created = self.run_program(LOG)
        self.assertEqual([title.rsplit(" ", 1)[1] for title, _, _ in created],
                         ["aud_1_2_the_audit_log_is_down", "lim_9_2_the_source_is_down"])

    def cin_2_3_a_finding_with_an_open_issue_opens_no_other(self):
        finding = {"finding": "a user waited too much"}
        _, created = self.run_program(REPORT, [open_findings.title_of("load", finding)])
        self.assertEqual(len(created), 1)
        self.assertIn("without its receipt", created[0][0])

    def cin_2_3_a_check_that_did_not_end_is_a_finding(self):
        for content in (None, "error: could not compile", '{"findings": []}'):
            _, created = self.run_program(content)
            self.assertEqual(len(created), 1, content)
            self.assertIn("did not reach its end", created[0][0])
        _, created = self.open_issues("")
        self.assertIn("did not reach its end", created[0][0], "the job itself did not end")

    def cin_2_3_the_open_issues_are_read_page_by_page(self):
        pages = [[{"title": str(number)} for number in range(100)], [{"title": "last"}]]
        titles = open_findings.open_titles(lambda path: pages.pop(0))
        self.assertEqual(len(titles), 101)

    def cin_2_3_an_issue_is_sent_once_and_its_failure_shows_no_token(self):
        refused = urllib.error.HTTPError("https://a.test.example", 503, "no", {}, None)
        environment = {"GITHUB_TOKEN": "invented-token", "GITHUB_REPOSITORY": "a/b"}
        with mock.patch.dict("os.environ", environment):
            with mock.patch("urllib.request.urlopen", side_effect=refused) as opened:
                with self.assertRaises(github_api.ApiError) as raised:
                    github_api.create_issue("title", "body", ("spec",))
        self.assertEqual(opened.call_count, 1)
        self.assertEqual(opened.call_args.args[0].get_method(), "POST")
        self.assertNotIn("invented-token", str(raised.exception))
