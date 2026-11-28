"""Unit tests of the release asset list (CIN-4.3, CIN-4.4, API-8.3, case 8)."""
import contextlib
import hashlib
import io
import pathlib
import tempfile
import unittest

import release_assets
import workspace

ROOT = workspace.REPOSITORY_ROOT
PLATFORMS = list(release_assets.PLATFORMS)


def write(path, content=b"invented"):
    """Write an invented file, creating its directory."""
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(content)


def built_directory(directory, version, platforms=PLATFORMS, skip=()):
    """Fill a directory with invented built assets of every platform, minus `skip`."""
    binaries, boms = release_assets.built_names(version, platforms)
    for name in [*binaries, *boms, release_assets.TRACEABILITY]:
        if name not in skip:
            write(directory / name, name.encode())


class ReleaseAssetTests(unittest.TestCase):
    """What the publishing job attaches, and what makes it attach nothing."""

    def setUp(self):
        """Give each test an empty assets directory."""
        self.temporary = tempfile.TemporaryDirectory()
        self.directory = pathlib.Path(self.temporary.name)

    def tearDown(self):
        """Remove the assets directory."""
        self.temporary.cleanup()

    def api_8_3_asset_list_contains_every_contract_schema(self):
        """Case 8: every file of `spec/contracts/schemas/` is an asset of the release."""
        built_directory(self.directory, "0.1.0")
        listed = release_assets.assets(ROOT, self.directory, "0.1.0", PLATFORMS)
        schemas = sorted((ROOT / "spec" / "contracts" / "schemas").iterdir())
        self.assertTrue(schemas)
        for schema in schemas:
            self.assertIn(schema, listed)

    def cin_4_3_asset_list_holds_every_asset_of_the_release(self):
        """Case 8: binaries, sums, bills of materials, OpenAPI and traceability are listed."""
        built_directory(self.directory, "0.1.0")
        names = [path.name for path in release_assets.assets(ROOT, self.directory, "0.1.0", PLATFORMS)]
        for expected in (
            "accipiter-0.1.0-linux-x86-64",
            "accipiter-worker-0.1.0-windows-x86-64.exe",
            "accipiter-0.1.0-macos-arm64.cdx.json",
            "accipiter-worker-0.1.0-macos-x86-64.cdx.json",
            "SHA256SUMS",
            "openapi.yaml",
            "traceability.md",
        ):
            self.assertIn(expected, names)
        self.assertEqual(len(names), len(set(names)))
        self.assertNotIn("compatibility-matrix.json", names)

    def cin_4_3_checksums_cover_every_binary(self):
        """`SHA256SUMS` holds the SHA-256 of each binary in the format of `sha256sum`."""
        built_directory(self.directory, "0.1.0")
        release_assets.assets(ROOT, self.directory, "0.1.0", PLATFORMS)
        lines = (self.directory / "SHA256SUMS").read_text().splitlines()
        self.assertEqual(len(lines), 8)
        name = "accipiter-0.1.0-linux-x86-64"
        self.assertIn(f"{hashlib.sha256(name.encode()).hexdigest()}  {name}", lines)

    def cin_4_4_missing_binary_attaches_nothing(self):
        """Case 7: a platform whose build is missing makes the list fail."""
        built_directory(self.directory, "0.1.0", skip=("accipiter-0.1.0-macos-arm64",))
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            code = release_assets.main(
                ["list", "--assets", str(self.directory), "--version", "0.1.0"], ROOT
            )
        self.assertEqual(code, 1)
        self.assertEqual(
            output.getvalue().splitlines(),
            ["FAIL release-assets", "CIN-4.4: missing assets: accipiter-0.1.0-macos-arm64"],
        )
        self.assertFalse((self.directory / "SHA256SUMS").exists())

    def cin_5_1_matrix_is_an_asset_from_0_3_0(self):
        """From 0.3.0 the compatibility matrix is required and attached."""
        built_directory(self.directory, "0.3.0")
        with self.assertRaises(release_assets.AssetError):
            release_assets.assets(ROOT, self.directory, "0.3.0", PLATFORMS)
        for name in release_assets.MATRIX:
            write(self.directory / name)
        names = [path.name for path in release_assets.assets(ROOT, self.directory, "0.3.0", PLATFORMS)]
        self.assertIn("compatibility-matrix.json", names)
        self.assertIn("compatibility-matrix.md", names)

    def cin_4_3_stage_copies_binaries_and_boms_under_release_names(self):
        """`stage` takes what Cargo built and names it for the release."""
        root = self.directory / "root"
        write(root / "target" / "release" / "accipiter.exe", b"one")
        write(root / "target" / "release" / "accipiter-worker.exe", b"two")
        write(root / "crates" / "accipiter-program" / "accipiter_bin.cdx.json")
        write(root / "crates" / "accipiter-worker" / "accipiter-worker_bin.cdx.json")
        staged = release_assets.stage(root, "windows-x86-64", "0.1.0", self.directory / "out")
        self.assertEqual(
            sorted(path.name for path in staged),
            [
                "accipiter-0.1.0-windows-x86-64.cdx.json",
                "accipiter-0.1.0-windows-x86-64.exe",
                "accipiter-worker-0.1.0-windows-x86-64.cdx.json",
                "accipiter-worker-0.1.0-windows-x86-64.exe",
            ],
        )
        self.assertEqual((self.directory / "out" / "accipiter-0.1.0-windows-x86-64.exe").read_bytes(), b"one")

    def cin_4_3_stage_fails_on_a_missing_build(self):
        """`stage` fails when a binary was not built."""
        with self.assertRaises(release_assets.AssetError):
            release_assets.stage(self.directory, "linux-x86-64", "0.1.0", self.directory / "out")

    def cin_4_3_unknown_platform_fails(self):
        """Only the four platforms of TEC-1.5 are accepted."""
        built_directory(self.directory, "0.1.0")
        with contextlib.redirect_stdout(io.StringIO()):
            code = release_assets.main(
                ["list", "--assets", str(self.directory), "--version", "0.1.0",
                 "--platforms", "linux-arm64"],
                ROOT,
            )
        self.assertEqual(code, 1)


if __name__ == "__main__":
    unittest.main()
