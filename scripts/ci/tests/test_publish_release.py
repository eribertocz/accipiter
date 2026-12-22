"""Unit tests of the publishing of a release, on fakes of the `gh` and `skopeo` calls (CIN-4.3,
CIN-4.4, CIN-4.7)."""
import contextlib
import io
import json
import pathlib
import tempfile
import unittest

import publish_release

TAG = "v0.1.0"
GUIDE = "https://github.com/example/accipiter/blob/v0.1.0/docs/verify-a-release.md"
NOTES = "Invented release notes.\n\n- First change."
NOT_FOUND = "release not found"
REFERENCE = "registry.example/accipiter:0.1.0"
DIGEST = "sha256:" + "a" * 64


class FakeGitHub:
    """A fake of the `gh release` command that records every call it receives."""

    def __init__(self, release=None, failing_upload_after=None, view_error=None):
        """Start with an existing release (a dict with `body` and `assets`) or with none."""
        self.release = release
        self.failing_upload_after = failing_upload_after
        self.view_error = view_error
        self.calls = []

    def __call__(self, arguments):
        """Answer one `gh` call with `(return code, standard output, standard error)`."""
        self.calls.append(list(arguments))
        command = arguments[:2]
        if command == ["release", "view"]:
            return self.view()
        if command == ["release", "upload"]:
            return self.upload(arguments[3:])
        if command == ["release", "delete-asset"]:
            self.release["assets"].remove(arguments[3])
            return 0, "", ""
        if command == ["release", "edit"]:
            return self.edit(arguments[3:])
        if command == ["release", "create"]:
            names = [pathlib.Path(path).name for path in arguments[3:] if not path.startswith("-")]
            self.release = {"body": "", "assets": names[2:], "draft": True}
            return 0, "", ""
        return 1, "", "unexpected call"

    def view(self):
        """Answer `gh release view`."""
        if self.view_error:
            return 1, "", self.view_error
        if self.release is None:
            return 1, "", NOT_FOUND
        assets = [{"name": name} for name in self.release["assets"]]
        return 0, json.dumps({"body": self.release["body"], "assets": assets}), ""

    def upload(self, paths):
        """Answer `gh release upload`, attaching assets until the configured failure."""
        for index, path in enumerate(paths):
            if self.failing_upload_after is not None and index >= self.failing_upload_after:
                return 1, "", "upload failed"
            self.release["assets"].append(pathlib.Path(path).name)
        return 0, "", ""

    def edit(self, options):
        """Answer `gh release edit`."""
        if options[:1] == ["--notes-file"]:
            self.release["body"] = pathlib.Path(options[1]).read_text(encoding="utf-8")
        if options == ["--draft=false"]:
            self.release["draft"] = False
        return 0, "", ""


class FakeRegistry:
    """A fake of `skopeo` that records its calls and answers a digest."""

    def __init__(self, digest=DIGEST, failing=None):
        """Answer `digest`; fail the command named `failing`."""
        self.digest, self.failing, self.calls = digest, failing, []

    def __call__(self, arguments):
        """Answer one `skopeo` call with `(return code, standard output, standard error)`."""
        self.calls.append(list(arguments))
        if arguments[0] == self.failing:
            return 1, "", "denied"
        return 0, f"{self.digest}\n" if arguments[0] == "inspect" else "", ""


class PublishReleaseTests(unittest.TestCase):
    """How the publishing job attaches the assets, with and without an existing release."""

    def setUp(self):
        """Give each test a directory with invented assets."""
        self.temporary = tempfile.TemporaryDirectory()
        directory = pathlib.Path(self.temporary.name)
        self.assets = []
        for name in ("accipiter-0.1.0-release.json", "openapi.yaml", "traceability.md"):
            (directory / name).write_text(name, encoding="utf-8")
            self.assets.append(str(directory / name))
        self.names = [pathlib.Path(path).name for path in self.assets]

    def tearDown(self):
        """Remove the directory."""
        self.temporary.cleanup()

    def publish(self, github, registry=None):
        """Publish the invented assets and image through the fakes; return the exit code."""
        registry = registry or FakeRegistry()

        def push():
            publish_release.push_image("image.oci.tar", REFERENCE, DIGEST, registry)

        with contextlib.redirect_stdout(io.StringIO()):
            return publish_release.publish(TAG, self.assets, GUIDE, push, github)

    def uploads(self, github):
        """Return the upload calls the fake received."""
        return [call for call in github.calls if call[:2] == ["release", "upload"]]

    def cin_4_3_existing_release_gets_every_asset_and_keeps_its_notes(self):
        """A release created from the web gets every asset in one upload; its notes stay."""
        github = FakeGitHub({"body": NOTES, "assets": []})
        self.assertEqual(self.publish(github), 0)
        self.assertEqual(github.release["assets"], self.names)
        self.assertEqual(len(self.uploads(github)), 1)
        self.assertTrue(github.release["body"].startswith(NOTES))
        self.assertEqual(github.release["body"].count(GUIDE), 1)
        self.assertTrue(github.release["body"].rstrip("\n").endswith(GUIDE))
        self.assertNotIn("--title", [part for call in github.calls for part in call])

    def cin_4_3_existing_release_gains_the_guide_line_once(self):
        """Notes that already end with the guide line are left as they are."""
        body = f"{NOTES}\n\n{publish_release.guide_line(GUIDE)}\n"
        github = FakeGitHub({"body": body, "assets": []})
        self.assertEqual(self.publish(github), 0)
        self.assertEqual(github.release["body"], body)
        self.assertFalse([call for call in github.calls if call[:2] == ["release", "edit"]])

    def cin_4_3_without_release_one_is_created_as_before(self):
        """A tag pushed with git gets a draft with every asset, then made public."""
        github = FakeGitHub()
        self.assertEqual(self.publish(github), 0)
        create = [call for call in github.calls if call[:2] == ["release", "create"]]
        self.assertEqual(len(create), 1)
        self.assertIn("--draft", create[0])
        self.assertIn("--verify-tag", create[0])
        self.assertEqual(create[0][-len(self.assets):], self.assets)
        self.assertEqual(github.release["assets"], self.names)
        self.assertFalse(github.release["draft"])
        self.assertEqual(github.release["body"].count(GUIDE), 0)
        self.assertIn(GUIDE, " ".join(create[0]))

    def cin_4_4_failed_upload_removes_the_assets_of_the_run_and_fails(self):
        """A failed upload deletes what this run attached and leaves the notes as they were."""
        github = FakeGitHub({"body": NOTES, "assets": ["invented-older-asset"]}, 2)
        self.assertEqual(self.publish(github), 1)
        self.assertEqual(github.release["assets"], ["invented-older-asset"])
        self.assertEqual(github.release["body"], NOTES)
        deleted = [call[3] for call in github.calls if call[:2] == ["release", "delete-asset"]]
        self.assertEqual(sorted(deleted), sorted(self.names[:2]))

    def cin_4_7_image_is_pushed_unchanged_under_its_version(self):
        """The image goes to the registry as it is, once, after every asset is attached."""
        github, registry = FakeGitHub({"body": NOTES, "assets": []}), FakeRegistry()
        self.assertEqual(self.publish(github, registry), 0)
        self.assertEqual(registry.calls[0], ["copy", "--preserve-digests",
                                             "oci-archive:image.oci.tar", f"docker://{REFERENCE}"])
        self.assertEqual([call[0] for call in registry.calls], ["copy", "inspect"])

    def cin_4_4_failed_push_removes_the_assets_of_the_run(self):
        """A push that fails, or that gives another digest, leaves the release as it was."""
        for registry in (FakeRegistry(failing="copy"), FakeRegistry(failing="inspect"),
                         FakeRegistry(digest="sha256:" + "b" * 64)):
            github = FakeGitHub({"body": NOTES, "assets": []})
            self.assertEqual(self.publish(github, registry), 1)
            self.assertEqual(github.release, {"body": NOTES, "assets": []})

    def cin_4_4_failed_push_leaves_an_empty_draft(self):
        """Without a release of the maintainer, a failed push never makes the draft public."""
        github = FakeGitHub()
        self.assertEqual(self.publish(github, FakeRegistry(failing="copy")), 1)
        self.assertTrue(github.release["draft"])
        self.assertEqual(github.release["assets"], [])

    def cin_4_4_failed_upload_pushes_no_image(self):
        """Nothing reaches the registry when the assets are not attached."""
        github, registry = FakeGitHub({"body": NOTES, "assets": []}, 1), FakeRegistry()
        self.assertEqual(self.publish(github, registry), 1)
        self.assertEqual(registry.calls, [])

    def cin_4_4_failed_view_attaches_nothing(self):
        """An error other than a missing release fails before anything is attached."""
        github = FakeGitHub(view_error="HTTP 502")
        self.assertEqual(self.publish(github), 1)
        self.assertEqual([call[:2] for call in github.calls], [["release", "view"]])


if __name__ == "__main__":
    unittest.main()
