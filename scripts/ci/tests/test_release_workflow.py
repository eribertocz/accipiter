"""Tests of the release workflow, on its parsed jobs (CIN-4.1, CIN-4.3, CIN-4.4, CIN-1.3).

The standard library has no YAML parser, so `parse_jobs` reads the small subset of YAML that the
job headers of `release.yml` use: the job keys, `needs`, `if` and `permissions`.
"""
import re
import unittest

import check_workflows
import workspace

DRY_RUN = workspace.REPOSITORY_ROOT / ".github" / "workflows" / "delivery.yml"
WORKFLOW = workspace.REPOSITORY_ROOT / ".github" / "workflows" / "release.yml"
KEY = re.compile(r"^(?P<indent> *)(?P<key>[A-Za-z0-9_-]+):\s*(?P<value>.*)$")
ITEM = re.compile(r"^ *- +(?P<value>.+)$")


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


if __name__ == "__main__":
    unittest.main()
