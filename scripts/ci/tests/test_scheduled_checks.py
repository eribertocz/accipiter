"""Tests of the scheduled checks `advisories`, `fuzz`, `mutants` and `upstream-watch` (CIN-2): a
finding put there on purpose opens one issue, and a second run opens none. Nothing is sent to
GitHub, and no advisory database, neighbor or target is read.
"""
import base64
import contextlib
import io
import json
import pathlib
import re
import subprocess
import tempfile
import tomllib
import unittest
from unittest import mock

import advisories
import check_approved_dependencies
import fuzz
import mutants
import open_findings
import upstream_watch
import workspace

WORKFLOWS = workspace.REPOSITORY_ROOT / ".github" / "workflows"
CHECKS = {
    "advisories": "29 7 * * *",
    "fuzz": "13 5 * * *",
    "upstream-watch": "47 7 * * *",
    "mutants": "41 4 * * 0",
}


def workflow(name):
    """Return the text of one workflow."""
    return (WORKFLOWS / f"{name}.yml").read_text(encoding="utf-8")


def completed(code, output=""):
    """Return a finished process with this code and output."""
    return subprocess.CompletedProcess([], code, output, "")


class ScheduledCheck(unittest.TestCase):
    """What every test here shares: a folder, silence and an invented GitHub."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = pathlib.Path(folder.name)
        self.report = self.folder / "report.json"
        self.issues = []
        pause = mock.patch("open_findings.time.sleep")
        pause.start()
        self.addCleanup(pause.stop)
        self.printed = io.StringIO()
        silence = contextlib.redirect_stdout(self.printed)
        silence.__enter__()
        self.addCleanup(silence.__exit__, None, None, None)

    def open_issues(self, check, report):
        """Open the issues of a report, as both jobs of a workflow do; return the new ones."""
        with contextlib.redirect_stdout(io.StringIO()) as printed:
            open_findings.main(["read", str(report)])
        before = len(self.issues)
        findings = printed.getvalue().strip().removeprefix("findings=")
        with mock.patch.dict("os.environ", {"FINDINGS": findings}):
            code = open_findings.main(
                ["open", check], fetch_json=self.listed,
                create_issue=lambda *issue: self.issues.append(issue))
        self.assertEqual(code, 0)
        return self.issues[before:]

    def listed(self, path):
        """Return the open issues with the labels that `path` asks for."""
        labels = set(re.search(r"labels=([^&]+)", path).group(1).split(","))
        return [{"title": title} for title, _, held in self.issues if labels <= set(held)]


class WorkflowTests(ScheduledCheck):
    """The four workflows."""

    def cin_2_1_cin_2_2_cin_2_5_cin_2_6_each_runs_at_its_time_and_by_hand(self):
        for name, cron in CHECKS.items():
            text = workflow(name)
            self.assertIn(f'on:\n  schedule:\n    - cron: "{cron}"\n  workflow_dispatch:\n\n', text)
            self.assertIn(f"run: just {name}\n", text)
            self.assertIn(f"scripts/ci/open_findings.py open {name}\n", text)

    def cin_1_3_only_the_job_that_opens_issues_may_write_them(self):
        for name in CHECKS:
            before, report = workflow(name).split("\n  report:\n")
            self.assertNotIn(": write", before, name)
            self.assertEqual(report.count("issues: write"), 1, name)

    def tec_5_1_every_tool_has_an_exact_version(self):
        for name in CHECKS:
            for line in re.findall(r"cargo install .*", workflow(name)):
                self.assertIn("--locked", line)
                for variable in re.findall(r"@\$\{(\w+)\}", line):
                    self.assertRegex(workflow(name), rf"\n  {variable}: \d+\.\d+\.\d+\n")
                self.assertEqual(line.count('"'), 2 * line.count("@${"), line)

    def cin_2_2_the_log_and_the_artifacts_of_fuzz_hold_no_input(self):
        self.assertNotIn("upload-artifact", workflow("fuzz"))

    def cin_2_6_every_crate_is_measured(self):
        listed = re.findall(r"^          - (accipiter-\w+)$", workflow("mutants"), re.MULTILINE)
        self.assertEqual(tuple(listed), mutants.CRATES)


class AdvisoryTests(ScheduledCheck):
    """The advisory check of `deny.toml`."""

    @staticmethod
    def diagnostic(code, advisory, *versions):
        """Return a line of `cargo deny` about an invented crate in `versions`."""
        graphs = [{"Krate": {"name": "invented", "version": version}} for version in versions]
        fields = {"severity": "error", "code": code, "advisory": advisory, "graphs": graphs}
        return json.dumps({"type": "diagnostic", "fields": fields})

    def check(self, code, output):
        """Run the check over what `cargo deny` said."""
        return advisories.check(self.report, lambda *_, **__: completed(code, output))

    def cin_2_1_an_advisory_opens_one_issue_and_a_second_run_none(self):
        advisory = {"id": "RUSTSEC-2026-9999", "title": "It is wrong"}
        output = self.diagnostic("vulnerability", advisory, "1.2.3") + '\n{"type":"summary"}\n'
        self.assertEqual(self.check(1, output), 1)
        (title, body, labels), = self.open_issues("advisories", self.report)
        self.assertIn("RUSTSEC-2026-9999 affects `invented 1.2.3`", title)
        self.assertIn("It is wrong", body)
        self.assertEqual(labels, ("spec", "spec-defect"))
        self.assertEqual(self.check(1, output), 1)
        self.assertEqual(self.open_issues("advisories", self.report), [])

    def cin_2_1_each_version_and_a_withdrawn_one_is_a_finding(self):
        output = "\n".join([
            self.diagnostic("unsound", {"id": "RUSTSEC-2026-9999", "title": "a"}, "1.0.0", "2.0.0"),
            self.diagnostic("yanked", None, "3.0.0"),
        ])
        self.assertEqual([finding["finding"] for finding in advisories.findings_of(output)], [
            "RUSTSEC-2026-9999 affects `invented 1.0.0`",
            "RUSTSEC-2026-9999 affects `invented 2.0.0`",
            "a withdrawn version affects `invented 3.0.0`",
        ])

    def cin_2_1_a_clean_run_leaves_nothing_and_a_broken_one_is_a_finding(self):
        self.assertEqual(self.check(0, ""), 0)
        self.assertFalse(self.report.exists())
        self.assertEqual(self.check(1, "error: cannot fetch the database"), 1)
        (title, _, _), = self.open_issues("advisories", self.report)
        self.assertIn("did not reach its end", title)


class UpstreamTests(ScheduledCheck):
    """The tags of the neighbors."""

    def watch(self, tags, issues=()):
        """Run the watch over the `tags` of Mergus and the texts of the issues."""
        listed = [{"title": text, "body": None} for text in issues]
        listed += [{"title": title, "body": body} for title, body, _ in self.issues]
        return upstream_watch.main(
            [str(self.report)],
            tags_of=lambda name: tags if name == "Mergus" else [],
            fetch_json=lambda path: listed)

    def cin_2_5_a_new_tag_opens_one_issue_and_a_second_run_none(self):
        self.assertEqual(self.watch(["v0.9.1", "v9.0.0"]), 1)
        (title, body, labels), = self.open_issues("upstream-watch", self.report)
        self.assertEqual(title, "[cross-module] Mergus v9.0.0 is published")
        self.assertIn("eribertocz/mergus/releases/tag/v9.0.0", body)
        self.assertEqual(labels, ("spec", "cross-module"))
        self.assertEqual(self.watch(["v0.9.1", "v9.0.0"]), 0, "its own issue names it")
        self.assertFalse(self.report.exists())

    def cin_2_5_only_the_neighbor_beside_its_tag_names_it(self):
        for text in ("Read Mergus v9.0.0", "the `v9.0.0` of Mergus", "eribertocz/mergus@v9.0.0",
                     "[0.10.0] Mergus 9.0.0 and what it changes"):
            self.assertTrue(upstream_watch.is_named("Mergus", "v9.0.0", [text]), text)
        for text in ("[9.0.0] Read Mergus v0.9.1", "Mergus v9.0.0-rc1", "Mergus v9.0.0.1",
                     "Menura v9.0.0", "Accipiter v9.0.0 needs Mergus",
                     "The plan\nIt waits for Mergus 9.0.0"):
            self.assertFalse(upstream_watch.is_named("Mergus", "v9.0.0", [text]), text)

    def cin_2_5_a_pull_request_is_no_issue(self):
        issues = [{"title": "Mergus v9.0.0", "body": None, "pull_request": {}}]
        self.assertEqual(upstream_watch.issue_texts(lambda path: issues), [])

    def cin_2_5_an_annotated_tag_is_read_once(self):
        listed = "a\trefs/tags/v9.0.0\nb\trefs/tags/v9.0.0^{}\n"
        run = mock.Mock(return_value=completed(0, listed))
        self.assertEqual(upstream_watch.read_tags("Mergus", run), ["v9.0.0"])

    def cin_2_5_a_neighbor_that_cannot_be_read_is_a_defect_of_the_watch(self):
        def unread(name):
            raise upstream_watch.WatchError(name)
        self.assertEqual(upstream_watch.main([str(self.report)], unread, lambda path: []), 1)
        (_, _, labels), = self.open_issues("upstream-watch", self.report)
        self.assertEqual(labels, ("spec", "spec-defect"))


ANSWERED = "thread panicked at src/lib.rs:36:5:\nTST-2.13 forbids: the answer is ACC_INTERNAL\n"
STOPPED = "==1== ERROR: libFuzzer: deadly signal\n"
CRASHED = f"thread panicked at crates/a/src/b.rs:7:9:\nindex 9\n{STOPPED}"
SLOW = "==1== ERROR: libFuzzer: timeout after 10 seconds\n"
FULL = "==1== ERROR: libFuzzer: out-of-memory (used: 3000Mb)\n"
ENDED = "INFO: exiting: 0 time: 1s\n"


class FuzzTests(ScheduledCheck):
    """The targets of garbage requests."""

    def run_target(self, target, kept, says, smaller=None):
        """Run an invented target that keeps the inputs `kept` and says `says` of each input."""
        def run(_, *arguments):
            options = dict(part.split("=", 1) for part in arguments if "=" in part)
            if "-artifact_prefix" in options:
                for number, content in enumerate(kept):
                    pathlib.Path(options["-artifact_prefix"], f"crash-{number}").write_bytes(content)
                return ENDED if not kept else ""
            if "-minimize_crash" in options:
                if smaller is not None:
                    pathlib.Path(options["-exact_artifact_path"]).write_bytes(smaller)
                return ""
            return says(pathlib.Path(arguments[-1]).read_bytes())

        with mock.patch.dict("os.environ", {"CI": "true"}):
            findings = fuzz.run_target(target, 1, run, self.folder)
        self.report.write_text(json.dumps({"findings": findings}), encoding="utf-8")
        return findings

    def cin_2_2_a_forbidden_answer_opens_one_issue_with_the_smallest_input(self):
        for expected in (1, 0):
            self.run_target("api_request", [b"longer", b"long"], lambda _: ANSWERED + STOPPED, b"s")
            opened = self.open_issues("fuzz", self.report)
            self.assertEqual(len(opened), expected)
        title, body, _ = self.issues[0]
        self.assertIn("the target `api_request`: the answer is ACC_INTERNAL", title)
        self.assertIn(f"`{base64.b64encode(b's').decode()}`", body)

    def cin_2_2_a_smaller_input_that_fails_in_another_way_is_not_the_one(self):
        def says(content):
            return CRASHED if content == b"s" else ANSWERED + STOPPED
        finding, = self.run_target("api_request", [b"long"], says, b"s")
        self.assertIn(base64.b64encode(b"long").decode(), finding["detail"])

    def cin_2_2_an_input_that_shows_a_weakness_is_not_published(self):
        for target in ("api_request", "mcp_request", "access_token", "session_ticket"):
            for output in (CRASHED, SLOW, FULL, STOPPED):
                finding, = self.run_target(target, [b"secret"], lambda _, said=output: said)
                (title, body, _), = self.open_issues("fuzz", self.report)
                self.issues.clear()
                everything = title + body + self.printed.getvalue()
                for hidden in ("secret", base64.b64encode(b"secret").decode(), "b.rs", "crash",
                               "seconds", "memory"):
                    self.assertNotIn(hidden, everything)
                self.assertIn(target, finding["finding"])
                self.assertIn("/actions/runs/", body)

    def cin_2_2_the_input_of_a_manifest_is_published_whatever_it_does(self):
        for output, cause in ((CRASHED, "a crash at crates/a/src/b.rs:7"),
                              (SLOW, "an input takes over 10 seconds"),
                              (FULL, "an input takes too much memory")):
            finding, = self.run_target("mergus_manifest", [b"{}"], lambda _, said=output: said)
            self.assertIn(cause, finding["finding"])
            self.assertIn("`e30=`", finding["detail"])

    def cin_2_2_a_target_or_a_failure_that_is_not_known_is_withheld(self):
        self.assertFalse(fuzz.is_published("new_door", fuzz.Failure(fuzz.CRASH, "a crash")))
        self.assertFalse(fuzz.is_published("api_request", fuzz.Failure("new kind", "a")))

    def cin_2_2_each_cause_is_one_finding(self):
        def says(content):
            return CRASHED if content == b"[" else SLOW
        found = self.run_target("mergus_manifest", [b"[", b"{", b"{{"], says)
        self.assertEqual(len(found), 2)

    def cin_2_2_a_target_that_ends_is_clean_and_one_that_does_not_is_a_finding(self):
        self.assertEqual(self.run_target("access_token", [], lambda _: ""), [])
        finding, = self.run_target("access_token", [b"x"], lambda _: "")
        self.assertIn("did not reach its end", finding["finding"])

    def tst_2_13_every_target_has_its_program_and_its_seeds(self):
        manifest = tomllib.loads((fuzz.FUZZ / "Cargo.toml").read_text(encoding="utf-8"))
        self.assertEqual({program["name"] for program in manifest["bin"]}, set(fuzz.TARGETS))
        for target in fuzz.TARGETS:
            self.assertTrue(any((fuzz.FUZZ / "corpus" / target).iterdir()), target)

    def tst_2_13_the_targets_run_the_dependencies_that_are_shipped(self):
        """The lock file of the targets adds only what `cargo-fuzz` needs."""
        def locked(path):
            packages = tomllib.loads(path.read_text(encoding="utf-8"))["package"]
            return {(package["name"], package["version"]) for package in packages
                    if "source" in package}
        added = locked(fuzz.FUZZ / "Cargo.lock") - locked(workspace.REPOSITORY_ROOT / "Cargo.lock")
        self.assertEqual({name for name, _ in added}, {"arbitrary", "libfuzzer-sys"},
                         "copy Cargo.lock to fuzz/ and run `cargo metadata` there")

    def tec_2_1_every_direct_dependency_of_the_targets_is_approved_and_exact(self):
        manifest = tomllib.loads((fuzz.FUZZ / "Cargo.toml").read_text(encoding="utf-8"))
        policy = (workspace.REPOSITORY_ROOT / "deny.toml").read_text(encoding="utf-8")
        approved = check_approved_dependencies.approved_list(policy)
        for name, given in manifest["dependencies"].items():
            if "path" not in given:
                self.assertIn(name, approved)
                self.assertEqual(
                    check_approved_dependencies.pinning_violations("fuzz", name, given), [])

    def tec_5_3_the_nightly_compiler_has_an_exact_date(self):
        text = (fuzz.FUZZ / "rust-toolchain.toml").read_text(encoding="utf-8")
        self.assertRegex(tomllib.loads(text)["toolchain"]["channel"], r"^nightly-\d{4}-\d\d-\d\d$")


SOURCE = """/// Does it (REC-1.3).
#[must_use]
fn named() -> bool {
    true
}

/// Does it.
fn unnamed() -> bool {
    true
}
"""


def outcome(summary, function, line):
    """Return what `cargo-mutants` says of a change in the line after `line` of the source."""
    return {"summary": summary, "scenario": {"Mutant": {
        "name": f"src/a.rs:{line + 1}:5: replace {function} -> bool with false",
        "file": "src/a.rs",
        "function": {"function_name": function, "span": {"start": {"line": line, "column": 1}}},
        "span": {"start": {"line": line + 1, "column": 5}},
    }}}


class MutantTests(ScheduledCheck):
    """The mutation score of the core crates."""

    def summary(self, *outcomes, crate="accipiter-core"):
        """Return the summary of a crate whose changes ended like `outcomes`."""
        (self.folder / "src").mkdir(exist_ok=True)
        (self.folder / "src" / "a.rs").write_text(SOURCE, encoding="utf-8")
        listed = [{"summary": "Success", "scenario": "Baseline"}, *outcomes]
        return mutants.summary_of(crate, {"outcomes": listed}, self.folder)

    def write(self, summaries):
        """Write one summary for each crate and join them; return the exit code."""
        for summary in summaries:
            path = self.folder / f"{summary['crate']}.json"
            path.write_text(json.dumps(summary), encoding="utf-8")
        return mutants.report(self.folder)

    def cin_2_6_the_score_counts_the_changes_that_compile(self):
        summary = self.summary(outcome("CaughtMutant", "named", 3), outcome("Timeout", "named", 3),
                               outcome("MissedMutant", "unnamed", 8), outcome("Unviable", "named", 3))
        self.assertEqual((summary["changes"], summary["noticed"], summary["score"]), (3, 2, 66.7))
        self.assertIsNone(self.summary()["score"])

    def cin_2_6_the_survivors_in_functions_that_a_rule_names_open_one_issue_of_the_crate(self):
        survivors = [outcome("MissedMutant", "named", 3), outcome("MissedMutant", "named", 3),
                     outcome("MissedMutant", "unnamed", 8)]
        summaries = [self.summary(*(survivors if crate == mutants.CRATES[0] else ()), crate=crate)
                     for crate in mutants.CRATES]
        for expected in (1, 0):
            self.assertEqual(self.write(summaries), 1)
            opened = self.open_issues("mutants", self.report)
            self.assertEqual(len(opened), expected)
        title, body = self.issues[0][:2]
        self.assertIn("no test of `accipiter-core` notices a change of a function", title)
        self.assertIn("`named` in `src/a.rs`, line 4.", body)
        self.assertNotIn("`unnamed`", body)
        self.assertEqual(len(json.loads(self.report.read_text("utf-8"))["crates"]), 8)

    def cin_2_6_a_long_list_of_functions_is_cut_and_the_title_stays(self):
        def finding(count):
            survivors = [{"file": "src/a.rs", "line": line, "function": f"f{line:02}",
                          "named_by_a_rule": True} for line in range(1, count + 1)]
            summaries = {crate: {"survivors": []} for crate in mutants.CRATES}
            found, = mutants.findings_of({**summaries, "accipiter-core": {"survivors": survivors}})
            return found

        few, many = finding(mutants.MOST_LISTED), finding(mutants.MOST_LISTED + 3)
        self.assertEqual(few["finding"], many["finding"])
        self.assertNotIn(" more", few["detail"])
        self.assertIn("`f20` in `src/a.rs`, line 20; and 3 more. The artifact", many["detail"])
        self.assertNotIn("`f21`", many["detail"])

    def cin_2_6_a_crate_that_was_not_measured_is_a_finding(self):
        self.assertEqual(self.write([self.summary(crate=name) for name in mutants.CRATES[1:]]), 1)
        (title, _, _), = self.open_issues("mutants", self.report)
        self.assertIn("`accipiter-core` was not measured", title)

    def cin_2_6_files_that_are_not_committed_are_never_changed(self):
        run = mock.Mock(return_value=completed(0, " M crates/a.rs\n"))
        self.assertEqual(mutants.run_crate("accipiter-core", run, self.folder), 1)
        self.assertEqual(run.call_count, 1)
