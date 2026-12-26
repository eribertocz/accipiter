"""Tests of the release workflow, on its parsed jobs (CIN-4.1, CIN-4.3, CIN-4.4, CIN-1.3).

The standard library has no YAML parser, so `parse_jobs` reads the small subset of YAML that the
job headers of `release.yml` use: the job keys, `needs`, `if` and `permissions`.
"""
import contextlib
import io
import json
import pathlib
import re
import tempfile
import unittest

import assets
import assemble
import build_compatibility_matrix
import changes
import check_release_tag
import check_workflows
import publish_release
import sheet
import workspace
import write_compatibility_results

DRY_RUN = workspace.REPOSITORY_ROOT / ".github" / "workflows" / "delivery.yml"
WORKFLOW = workspace.REPOSITORY_ROOT / ".github" / "workflows" / "release.yml"
CI = workspace.REPOSITORY_ROOT / ".github" / "workflows" / "ci.yml"
JOB_NAME = re.compile(r"^    name: (?P<name>.+)$")
JOB_IF = re.compile(r"^    if:(?P<value>.*)$")
DEEPER = re.compile(r"^ {5,}\S")
KEY = re.compile(r"^(?P<indent> *)(?P<key>[A-Za-z0-9_-]+):\s*(?P<value>.*)$")
ITEM = re.compile(r"^ *- +(?P<value>.+)$")
# A job-level condition that holds only after a failure: `failure()`, or a result compared with it.
AFTER_FAILURE = re.compile(r"(?<!!)\bfailure\(\)|== *'failure'")


def scalar_list(value):
    """Return the items of an inline YAML list `[a, b]`, or the single scalar."""
    value = value.strip()
    if value.startswith("[") and value.endswith("]"):
        return [item.strip() for item in value[1:-1].split(",") if item.strip()]
    return [value] if value else []


def parse_jobs(text):
    """Return each job of a workflow with its `needs`, its `if` and its `permissions`."""
    jobs, job, block = {}, None, None
    in_jobs = False
    for line in text.splitlines():
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        key = KEY.match(line)
        indent = len(line) - len(line.lstrip())
        if indent == 0:
            in_jobs = bool(key and key.group("key") == "jobs")
            continue
        if not in_jobs:
            continue
        if indent == 2 and key:
            job = jobs.setdefault(key.group("key"), {"needs": [], "if": None, "permissions": {}})
            block = None
        elif indent == 4 and key:
            name, value = key.group("key"), key.group("value")
            block = name if not value else None
            if name == "needs":
                job["needs"] = scalar_list(value)
            elif name == "if":
                job["if"] = value
            elif name == "permissions" and value:
                job["permissions"] = {"(inline)": value}
        elif indent == 6 and block == "permissions" and key:
            job["permissions"][key.group("key")] = key.group("value")
        elif indent == 6 and block == "needs" and ITEM.match(line):
            job["needs"].append(ITEM.match(line).group("value").strip())
    return jobs


def triggers(text):
    """Return the lines of the top-level `on:` block."""
    lines, inside = [], False
    for line in text.splitlines():
        if line and not line.startswith(" "):
            inside = line.startswith("on:")
            continue
        if inside and line.strip():
            lines.append(line.strip())
    return lines


def job_texts(path):
    """Return the text of each job of a workflow, by its key."""
    lines = path.read_text(encoding="utf-8").splitlines()
    return {key: block for key, _, block in check_workflows.job_blocks(lines)}


def condition(block):
    """Return the whole job-level `if:` of a job, its following lines included, or ''."""
    for index, line in enumerate(block):
        match = JOB_IF.match(line)
        if match:
            value = [match.group("value")]
            for following in block[index + 1:]:
                if not DEEPER.match(following):
                    break
                value.append(following)
            return " ".join(value)
    return ""


def check_names(block):
    """Return the names of the check runs of a job: one, or one per variant of its matrix."""
    name = next(match.group("name") for match in map(JOB_NAME.match, block) if match)
    variable = re.search(r"\$\{\{ matrix\.(\w+) \}\}", name)
    if not variable:
        return [name]
    text = "\n".join(block)
    if variable.group(1) == "check":
        values = re.search(r"^        check:\n((?:          - .+\n)+)", text, re.MULTILINE)
        found = [line.strip().removeprefix("- ") for line in values.group(1).splitlines()]
    else:
        found = re.findall(rf"^          - {variable.group(1)}: (.+)$", text, re.MULTILINE)
    return [name.replace(variable.group(0), value) for value in found]


def check_names_by_condition(directory):
    """Return the check names of the jobs of every workflow: those that run only after a failure,
    and all the others."""
    after_failure, others = set(), set()
    for path in sorted(directory.glob("*.yml")):
        for block in job_texts(path).values():
            found = after_failure if AFTER_FAILURE.search(condition(block)) else others
            found.update(check_names(block))
    return after_failure, others


def released_jobs(failing=()):
    """Return the jobs of a release run as the API lists them: both calls of the real `ci.yml`.

    In the part that does not run it, a job with a job-level `if:` is skipped, and a matrix job,
    whose steps alone have an `if:`, ends as `success`. `failing` names the jobs that fail.
    """
    jobs = []
    for call, part in (("checks", "linux"), ("platforms", "platforms")):
        running = changes.part_checks(part)
        for block in job_texts(CI).values():
            for name in check_names(block):
                skipped = "needs.changes" in condition(block) and name not in running
                full_name = f"{call} / {name}"
                conclusion = "skipped" if skipped else "success"
                if full_name in failing:
                    conclusion = "failure"
                jobs.append({"name": full_name, "status": "completed", "conclusion": conclusion})
    return jobs


class ReleaseWorkflowTests(unittest.TestCase):
    """The structure of `release.yml`."""

    @classmethod
    def setUpClass(cls):
        """Parse the workflow once."""
        cls.text = WORKFLOW.read_text(encoding="utf-8")
        cls.jobs = parse_jobs(cls.text)

    def cin_4_4_publish_depends_on_every_other_job(self):
        """Case 7: the publishing job needs every other job, so a failed build attaches nothing."""
        others = sorted(name for name in self.jobs if name != "publish")
        self.assertEqual(sorted(self.jobs["publish"]["needs"]), others)

    def cin_4_4_publish_runs_only_on_success(self):
        """The publishing job keeps the default condition: every needed job succeeded."""
        self.assertIsNone(self.jobs["publish"]["if"])
        for name, job in self.jobs.items():
            self.assertNotRegex(job["if"] or "", r"always\(\)|failure\(\)|cancelled\(\)", name)

    def cin_4_4_every_job_after_verify_needs_it(self):
        """Nothing is built, attested or published before the tag is verified."""
        for name, job in self.jobs.items():
            if name != "verify":
                self.assertIn("verify", job["needs"], name)

    def cin_4_3_builds_on_the_four_platforms(self):
        """The build job runs on the four platforms of `ci.yml`, with `--locked`."""
        for platform in ("linux-x86-64", "macos-x86-64", "macos-arm64", "windows-x86-64"):
            self.assertIn(f"- platform: {platform}", self.text)
        self.assertIn("python scripts/release/build.py", self.text)

    def cin_4_9_nothing_is_published_before_the_check(self):
        """Only `publish` writes to the release or the registry, and it needs `check`, which has
        no condition and no `--dry-run`, so any finding stops the release."""
        self.assertIn("check", self.jobs["publish"]["needs"])
        self.assertIn("sign", self.jobs["check"]["needs"])
        self.assertIsNone(self.jobs["check"]["if"])
        before = self.text[:self.text.index("  publish:\n")]
        self.assertNotRegex(before, r"\n[^#\n]*(gh release|publish_release|skopeo|docker push)")
        self.assertIn("scripts/release/delivery_check.py", before)
        self.assertNotIn("--dry-run", self.text)

    def cin_4_8_every_file_is_signed_alone(self):
        """One job per file, with one subject, whose bundle takes the name of the file."""
        self.assertIn("file: ${{ fromJSON(needs.verify.outputs.signed) }}", self.text)
        subjects = re.findall(r"subject-path: (.+)", self.text)
        self.assertEqual(subjects, ["release-files/${{ matrix.file }}"])
        self.assertIn('"bundle/${FILE}.sigstore.json"', self.text)

    def cin_4_9_dry_run_builds_as_the_release_does(self):
        """The build job of the dry run has the steps of the release, on the commit proposed; it
        signs nothing and can write nothing."""
        dry_run = DRY_RUN.read_text(encoding="utf-8")
        steps = [text[text.index("    runs-on: ${{ matrix.runner }}"):] for text in
                 (self.text, dry_run)]
        released, tried = (text[:text.index("\n\n")].splitlines() for text in steps)
        added = [line.strip() for line in tried if line not in released]
        self.assertEqual(added, ["ref: ${{ github.event.pull_request.head.sha || github.sha }}"])
        self.assertEqual([line for line in released if line not in tried], [])
        self.assertNotRegex(dry_run, r"attest|: write")
        self.assertIn("just release-dry-run", dry_run)

    def cin_4_9_dry_run_and_release_share_their_scripts(self):
        """The recipe of the dry run calls the scripts that the release calls."""
        justfile = (workspace.REPOSITORY_ROOT / "justfile").read_text(encoding="utf-8")
        for script in ("assemble", "start_check", "delivery_check"):
            self.assertIn(f"scripts/release/{script}.py", self.text)
            self.assertIn(f"scripts/release/{script}.py", justfile)

    def cin_4_1_runs_only_on_version_tags(self):
        """The workflow runs only on `push` of tags `v*.*.*` and creates no tag."""
        self.assertEqual(triggers(self.text), ["push:", "tags:", '- "v*.*.*"'])
        self.assertNotRegex(self.text, r"git tag|git push|gh api .*refs")

    def cin_1_3_least_permissions(self):
        """Write permissions exist only where needed; the default is none."""
        self.assertIn("\npermissions: {}\n", self.text)
        for name, job in self.jobs.items():
            permissions = job["permissions"]
            self.assertTrue(permissions, name)
            writes = sorted(key for key, value in permissions.items() if value == "write")
            expected = {
                "publish": ["contents", "packages"],
                "sign": ["attestations", "id-token"],
            }.get(name, [])
            self.assertEqual(writes, expected, name)

    def cin_1_3_release_actions_pinned(self):
        """Every action of the release workflow is pinned by full commit hash."""
        self.assertEqual(
            [message for message in check_workflows.violations(WORKFLOW.parent)
             if "release.yml" in message],
            [],
        )


class RehearsalTests(unittest.TestCase):
    """The rehearsal of the tag check, and the jobs it accepts as skipped."""

    def cin_4_3_release_only_jobs_are_those_of_the_workflow(self):
        """The list holds every job of `ci.yml` whose `if:` depends on the part, and no other."""
        found = [name for block in job_texts(CI).values() if "inputs.part" in condition(block)
                 for name in check_names(block)]
        self.assertEqual(sorted(found), sorted(check_release_tag.RELEASE_ONLY_JOBS))

    def cin_4_3_failure_only_jobs_are_those_of_the_workflows(self):
        """The list holds every job that a workflow runs only after a failure, and no other; no
        other job shares its name, or it could be skipped unseen."""
        after_failure, others = check_names_by_condition(WORKFLOW.parent)
        self.assertEqual(sorted(after_failure), sorted(check_release_tag.FAILURE_ONLY_JOBS))
        self.assertEqual(after_failure & others, set())

    def cin_4_3_new_failure_only_job_is_found(self):
        """An invented workflow: each form of the condition is seen, and no other condition."""
        conditions = {"a": "failure()", "b": "always() && needs.x.result == 'failure'",
                      "c": "${{ failure() }}", "d": "always()", "e": "!failure()"}
        text = "jobs:\n" + "".join(
            f"  {name}:\n    name: {name}\n    if: {value}\n    runs-on: ubuntu-24.04\n"
            for name, value in conditions.items()
        )
        with tempfile.TemporaryDirectory() as directory:
            pathlib.Path(directory, "new.yml").write_text(text, encoding="utf-8")
            found = check_names_by_condition(pathlib.Path(directory))
        self.assertEqual(found, ({"a", "b", "c"}, {"d", "e"}))

    def cin_4_9_rehearsal_checks_the_tag_as_the_release_does(self):
        """Only outside pull requests, with the permissions of the release; only it waits."""
        released, tried = (parse_jobs(path.read_text(encoding="utf-8"))["verify"]
                           for path in (WORKFLOW, DRY_RUN))
        self.assertEqual(tried["if"], "github.event_name != 'pull_request'")
        self.assertEqual(tried["permissions"], released["permissions"])
        step = "\n".join(job_texts(DRY_RUN)["verify"])
        self.assertIn('--tag "v${version}" --commit "$GITHUB_SHA" --run "$GITHUB_RUN_ID" --wait',
                      step)
        self.assertNotIn(check_release_tag.WAIT_OPTION, WORKFLOW.read_text(encoding="utf-8"))

    def cin_4_9_rehearsal_leaves_room_for_its_wait(self):
        """The time limit of the job is longer than the wait."""
        limit = re.search(r"timeout-minutes: (\d+)", "\n".join(job_texts(DRY_RUN)["verify"]))
        self.assertGreater(int(limit.group(1)) * 60, check_release_tag.WAIT_SECONDS)

    def cin_4_9_rehearsal_starts_with_the_release_sheet(self):
        """A push to `main` that changes the sheet starts it, and so does a person."""
        found = triggers(DRY_RUN.read_text(encoding="utf-8"))
        self.assertEqual(
            found[found.index("push:"):],
            ["push:", "branches:", "- main", "paths:", '- "delivery/release-sheet.toml"',
             "workflow_dispatch:"],
        )


class UnrehearsedStepTests(unittest.TestCase):
    """The steps of `release.yml` that no rehearsal runs, against the real workflows and scripts."""

    @classmethod
    def setUpClass(cls):
        """Read the workflows once."""
        cls.text = WORKFLOW.read_text(encoding="utf-8")
        cls.jobs = job_texts(WORKFLOW)
        cls.headers = parse_jobs(cls.text)

    def cin_4_3_ci_is_called_once_per_part(self):
        """The two calls name the parts of `changes.py`, which together run every check once."""
        parts = {name: re.search(r"^      part: (\w+)$", "\n".join(block), re.MULTILINE).group(1)
                 for name, block in self.jobs.items()
                 if "    uses: ./.github/workflows/ci.yml" in block}
        self.assertEqual(parts, {"checks": "linux", "platforms": "platforms"})
        self.assertEqual(set(parts.values()), set(changes.PARTS))
        first, second = (changes.part_checks(part) for part in parts.values())
        self.assertFalse(first & second)
        self.assertEqual(first | second, set(changes.CODE_CHECKS))
        self.assertIn("checks", self.headers["platforms"]["needs"])

    def cin_4_3_calls_can_start(self):
        """A called job may not ask for more than its caller gives, or GitHub refuses the whole
        workflow; and a caller grouped as `ci.yml` is would wait for itself."""
        called = parse_jobs(CI.read_text(encoding="utf-8"))
        for caller in ("checks", "platforms"):
            for name, job in called.items():
                self.assertLessEqual(job["permissions"].items(),
                                     self.headers[caller]["permissions"].items(), name)
        self.assertNotIn("\nconcurrency:", self.text)

    def cin_4_3_every_artifact_read_was_written_before(self):
        """Every download of the release names an artifact that a job it needs uploads."""
        called = "\n".join("\n".join(block) for block in job_texts(CI).values())
        for name, block in self.jobs.items():
            needed = "\n".join("\n".join(self.jobs[need]) for need in self.headers[name]["needs"])
            if "platforms" in self.headers[name]["needs"]:
                needed += called
            text = "\n".join(block)
            for read in re.findall(r"actions/download-artifact@.+\n        with:\n"
                                   r"          (?:name|pattern): (\S+)", text):
                self.assertIn(f"          name: {read.rstrip('*')}", needed, f"{name} {read}")

    def matrix_of(self, jobs):
        """Write the results of a release run of this repository, then build its matrix."""
        with tempfile.TemporaryDirectory() as directory, contextlib.redirect_stdout(io.StringIO()):
            path = pathlib.Path(directory, "results.json")
            code = write_compatibility_results.main(
                ["--run", "7", "--commit", "0" * 40, "--counts", directory, "--output", str(path)],
                lambda _: {"total_count": len(jobs), "jobs": jobs},
            )
            self.assertEqual(code, 0)
            return build_compatibility_matrix.build(json.loads(path.read_text(encoding="utf-8")))

    def cin_5_1_green_release_run_gives_a_row_per_platform(self):
        """The jobs of both calls give the four platforms, without a problem."""
        rows, problems = self.matrix_of(released_jobs())
        self.assertEqual(problems, [])
        self.assertEqual([row["platform"] for row in rows],
                         ["linux-x86-64", "macos-arm64", "macos-x86-64", "windows-x86-64"])

    def cin_5_4_failed_platform_is_not_hidden_by_the_other_part(self):
        """The `platforms` jobs of the Linux part end green without running anything."""
        _, problems = self.matrix_of(released_jobs(["platforms / platforms (macos-arm64)"]))
        self.assertEqual(problems, ["CIN-5.4: check 'platforms (macos-arm64)' of row "
                                    "macos-arm64/duckdb did not pass (failure)"])

    def cin_4_4_assembled_and_signed_files_are_those_attached(self):
        """What `assemble.py` writes with the real attached files, and one bundle for each signed
        file, is exactly what `assets.py` accepts."""
        version = check_release_tag.workspace_version(workspace.REPOSITORY_ROOT)
        attached = [build_compatibility_matrix.JSON_NAME, build_compatibility_matrix.MARKDOWN_NAME,
                    pathlib.PurePosixPath(re.search(r"path: (target/traceability\.md)",
                                                    self.text).group(1)).name]
        with tempfile.TemporaryDirectory() as directory:
            source, output = pathlib.Path(directory, "attached"), pathlib.Path(directory, "files")
            source.mkdir()
            output.mkdir()
            for name in attached:
                (source / name).write_text(name, encoding="utf-8")
            assemble.copy_attached(source, output)
            for name in sheet.signed_files(version):
                (output / name).write_text(name, encoding="utf-8")
                (output / f"{name}.sigstore.json").write_text(name, encoding="utf-8")
            listed = assets.assets(output, version)
            self.assertEqual({path.name for path in listed},
                             {path.name for path in output.iterdir()})

    def cin_4_4_publish_passes_every_option_of_its_script(self):
        """The command of `publish` gives each option once, and the files by their real names."""
        block = "\n".join(self.jobs["publish"])
        command = block[block.index("python3 scripts/ci/publish_release.py"):]
        self.assertEqual(sorted(re.findall(r"(--[a-z]+) ", command)),
                         sorted(publish_release.OPTIONS))
        for name in (sheet.sheet_name("${VERSION}"), sheet.image_name("${VERSION}")):
            self.assertIn(f'"release-files/{name}"', block)


if __name__ == "__main__":
    unittest.main()
