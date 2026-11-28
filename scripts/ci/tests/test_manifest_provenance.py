"""Unit tests of the manifest provenance check (CFS-2.2, conformance-suite.md case 5)."""
import contextlib
import hashlib
import pathlib
import tempfile
import unittest

import check_manifest_provenance
import workspace

MANIFEST = b"invented: manifest\n"
DIGEST = hashlib.sha256(MANIFEST).hexdigest()


@contextlib.contextmanager
def manifests(provenance=None, files=(("readings.yaml", MANIFEST),)):
    """An invented repository with these manifests and this `provenance.toml`; yield its root."""
    with tempfile.TemporaryDirectory() as directory:
        root = pathlib.Path(directory)
        folder = root.joinpath(*check_manifest_provenance.MANIFESTS)
        folder.mkdir(parents=True)
        for name, content in files:
            (folder / name).write_bytes(content)
        if provenance is not None:
            (folder / "provenance.toml").write_text(provenance, encoding="utf-8")
        yield root


def entry(file="readings.yaml", release="0.4.0", digest=DIGEST):
    """One entry of `provenance.toml`."""
    return f'[[manifest]]\nfile = "{file}"\nmergus_release = "{release}"\nsha256 = "{digest}"\n'


class ManifestProvenanceTests(unittest.TestCase):
    """A test manifest is a copy of a published one, with its release and hash."""

    def cfs_2_2_manifest_with_provenance_passes(self):
        """A manifest with its release and the right hash passes."""
        with manifests(entry()) as root:
            self.assertEqual(check_manifest_provenance.violations(root), [])

    def cfs_2_2_manifest_without_provenance_fails(self):
        """Case 5: a manifest written by hand, without an entry, fails."""
        with manifests("# No entry.\n") as root:
            self.assertEqual(
                check_manifest_provenance.violations(root),
                ["CFS-2.2: readings.yaml has no entry in provenance.toml"],
            )
        with manifests(None) as root:
            self.assertEqual(
                check_manifest_provenance.violations(root),
                ["CFS-2.2: readings.yaml has no entry in provenance.toml"],
            )

    def cfs_2_2_manifest_with_wrong_hash_fails(self):
        """A manifest changed after it was copied fails."""
        with manifests(entry(digest="0" * 64)) as root:
            self.assertEqual(
                check_manifest_provenance.violations(root),
                ["CFS-2.2: readings.yaml: SHA-256 differs from provenance.toml"],
            )

    def cfs_2_2_malformed_entries_fail(self):
        """An entry without a release, with a bad hash or naming no file fails."""
        provenance = entry(release="latest", digest="ABC") + entry(file="gone.yaml")
        with manifests(provenance) as root:
            self.assertEqual(
                check_manifest_provenance.violations(root),
                [
                    "CFS-2.2: readings.yaml: mergus_release is not a published release x.y.z",
                    "CFS-2.2: readings.yaml: sha256 is not 64 lower-case hexadecimal digits",
                    "CFS-2.2: provenance.toml: entry 'gone.yaml' names no manifest file",
                ],
            )

    def cfs_2_2_empty_directory_passes(self):
        """In 0.1.0 the directory may be empty."""
        with manifests("# No manifest yet.\n", files=()) as root:
            self.assertEqual(check_manifest_provenance.violations(root), [])

    def cfs_2_2_real_repository_passes(self):
        """The manifests of this repository have their provenance."""
        self.assertEqual(check_manifest_provenance.violations(workspace.REPOSITORY_ROOT), [])


if __name__ == "__main__":
    unittest.main()
