"""Unit tests of the files of a release: archives, bills, image, sheet and list (CIN-4.7, CIN-4.8,
CIN-4.4). The programs and the base layers are invented; nothing is downloaded or built."""
import gzip
import hashlib
import io
import json
import pathlib
import tarfile
import tempfile
import unittest
import zipfile

import archive
import assets
import commands
import components
import documents
import image
import platforms
import sheet

VERSION = commands.workspace_version()
COMMIT = "0" * 39 + "1"
MODIFIED = 1_700_000_000
LINUX = platforms.platform("linux-x86-64")
WINDOWS = platforms.platform("windows-x86-64")
PROGRAMS = {"accipiter": b"invented program", "accipiter-worker": b"invented worker"}
COMPONENTS = [
    components.Component("one", "1.0.0", "MIT", "pkg:cargo/one@1.0.0", ("Text A\n",)),
    components.Component("two", "2.0.0", "MIT OR Apache-2.0", None, ("Text A\n", "Text B\n")),
]


def linux_archive():
    """Return the archive of the invented Linux programs."""
    return archive.archive(LINUX, PROGRAMS, b"license\n", b"notices\n", MODIFIED)


def base_layer():
    """Return an invented base layer."""
    return archive.tar_gz([("etc/invented", b"base", archive.FILE_MODE)], MODIFIED)


def invented_image():
    """Return the image layout archive of the invented programs and its digest."""
    layer = image.program_layer(PROGRAMS, b"license\n", b"notices\n", MODIFIED)
    return image.image(VERSION, COMMIT, MODIFIED, [base_layer(), layer])


def blobs(content):
    """Return the files of an image layout archive, by name."""
    with tarfile.open(fileobj=io.BytesIO(content)) as opened:
        return {member.name: opened.extractfile(member).read() for member in opened
                if member.isfile()}


class ArchiveTests(unittest.TestCase):
    """The archives and the bills of materials."""

    def cin_4_8_tar_holds_its_four_files_at_its_root(self):
        """Regular files only, sorted, with the modes and the time fixed."""
        with tarfile.open(fileobj=io.BytesIO(linux_archive())) as opened:
            members = opened.getmembers()
            self.assertEqual(opened.extractfile("accipiter").read(), PROGRAMS["accipiter"])
        self.assertEqual([(member.name, member.mode) for member in members],
                         [("LICENSE", 0o644), ("NOTICES", 0o644), ("accipiter", 0o755),
                          ("accipiter-worker", 0o755)])
        for member in members:
            self.assertTrue(member.isreg())
            self.assertEqual((member.mtime, member.uid, member.gid, member.uname),
                             (MODIFIED, 0, 0, ""))

    def cin_4_8_windows_archive_is_a_zip(self):
        """The Windows archive holds the `.exe` programs."""
        programs = {f"{name}.exe": content for name, content in PROGRAMS.items()}
        content = archive.archive(WINDOWS, programs, b"license\n", b"notices\n", MODIFIED)
        with zipfile.ZipFile(io.BytesIO(content)) as opened:
            self.assertEqual(opened.namelist(),
                             ["LICENSE", "NOTICES", "accipiter-worker.exe", "accipiter.exe"])
            self.assertIsNone(opened.testzip())

    def cin_4_8_same_input_gives_the_same_bytes(self):
        """The archive and the image depend on nothing but their content and the commit."""
        self.assertEqual(linux_archive(), linux_archive())
        self.assertEqual(invented_image(), invented_image())
        self.assertEqual(linux_archive()[4:8], b"\0\0\0\0")

    def cin_4_8_bill_describes_both_programs_and_every_component(self):
        """Every entry has a name, a version and an SPDX expression; no time or serial number."""
        document = json.loads(documents.bill(VERSION, COMPONENTS))
        self.assertEqual([entry["name"] for entry in document["components"]],
                         ["accipiter", "accipiter-worker", "one", "two"])
        for entry in document["components"]:
            self.assertTrue(entry["version"] and entry["licenses"][0]["expression"])
        self.assertNotIn("serialNumber", document)
        self.assertNotIn("timestamp", document["metadata"])

    def cin_4_8_notices_hold_each_text_once_under_its_components(self):
        """A shared license text is written once, under the names of every owner."""
        text = documents.notices(VERSION, COMPONENTS)
        self.assertEqual((text.count("Text A\n"), text.count("Text B\n")), (1, 1))
        self.assertIn("one 1.0.0\ntwo 2.0.0\n" + documents.RULE, text)

    def cin_4_8_component_without_a_license_fails(self):
        """A crate without an SPDX license, or without a license text, stops the release."""
        with self.assertRaises(commands.ReleaseError):
            components.license_expression({"name": "one", "version": "1.0.0"})
        with tempfile.TemporaryDirectory() as directory:
            package = {"manifest_path": f"{directory}/Cargo.toml", "source": "registry+x",
                       "name": "one", "version": "1.0.0", "license": "MIT"}
            with self.assertRaises(commands.ReleaseError):
                components.crate_texts(package, commands.ROOT)

    def cin_4_8_undeclared_engine_directory_fails(self):
        """A library that a new DuckDB embeds cannot be left out unseen."""
        with tempfile.TemporaryDirectory() as directory:
            sources = pathlib.Path(directory)
            (sources / "third_party" / "known").mkdir(parents=True)
            declared = {"not_compiled": [], "component": [{"directory": "known"}]}
            components.check_engine_directories(declared, sources)
            (sources / "third_party" / "invented").mkdir()
            with self.assertRaisesRegex(commands.ReleaseError, "invented"):
                components.check_engine_directories(declared, sources)


class ImageTests(unittest.TestCase):
    """The container image."""

    def setUp(self):
        """Read the image back."""
        self.content, self.digest = invented_image()
        self.files = blobs(self.content)
        self.manifest = json.loads(self.blob(self.digest))
        self.settings = json.loads(self.blob(self.manifest["config"]["digest"]))

    def blob(self, digest):
        """Return a blob, after checking that its name is its digest."""
        content = self.files["blobs/sha256/" + digest.removeprefix("sha256:")]
        self.assertEqual(image.digest_of(content), digest)
        return content

    def cin_4_7_image_holds_the_programs_of_the_archive(self):
        """The last layer has the same bytes as the archive, and no layer of the base changes."""
        first, last = (self.blob(layer["digest"]) for layer in self.manifest["layers"])
        self.assertEqual(first, base_layer())
        with tarfile.open(fileobj=io.BytesIO(last)) as layer:
            for name, content in PROGRAMS.items():
                self.assertEqual(layer.extractfile(f"usr/local/bin/{name}").read(), content)
        self.assertEqual(self.settings["rootfs"]["diff_ids"],
                         [image.digest_of(gzip.decompress(layer)) for layer in (first, last)])

    def cin_4_7_image_serves_unprivileged_with_its_probe(self):
        """User, command, volumes and health check of the image."""
        settings = self.settings["config"]
        self.assertEqual(settings["User"], "65532:65532")
        self.assertEqual(settings["Entrypoint"] + settings["Cmd"],
                         ["/usr/local/bin/accipiter", "serve", "--config",
                          "/etc/accipiter/accipiter.toml"])
        self.assertEqual(settings["Healthcheck"]["Test"][:3],
                         ["CMD", "/usr/local/bin/accipiter", "probe"])
        self.assertEqual(sorted(settings["Volumes"]), sorted(image.PLACES))

    def cin_4_7_every_directory_has_an_entry_before_its_files(self):
        """Without it, `skopeo` gives the directory to root, which an ordinary user cannot."""
        seen = set()
        with tarfile.open(fileobj=io.BytesIO(self.content)) as opened:
            for member in opened:
                parents = {str(parent) for parent in pathlib.PurePosixPath(member.name).parents}
                self.assertLessEqual(parents - {"."}, seen, member.name)
                self.assertEqual((member.uid, member.gid, member.mtime), (0, 0, MODIFIED))
                if member.isdir():
                    self.assertEqual(member.mode, archive.DIRECTORY_MODE)
                    seen.add(member.name)
        self.assertEqual(seen, {"blobs", "blobs/sha256"})

    def cin_4_7_digest_is_that_of_the_layout(self):
        """The digest given to the sheet is the one the archive names."""
        with tempfile.TemporaryDirectory() as directory:
            path = pathlib.Path(directory) / "image.oci.tar"
            path.write_bytes(self.content)
            self.assertEqual(image.archive_digest(path), self.digest)

    def cin_4_7_changed_base_layer_fails(self):
        """A base layer whose bytes differ from its pinned digest stops the release."""
        def read(address, token=None):
            return b"other" if token else b'{"token": "invented"}'

        with self.assertRaisesRegex(commands.ReleaseError, "CIN-4.7"):
            image.base_layers(read=read)


class SheetTests(unittest.TestCase):
    """The release sheet, the checksums and the list of assets."""

    def setUp(self):
        """Give each test the files that the sheet lists, invented."""
        self.temporary = tempfile.TemporaryDirectory()
        self.directory = pathlib.Path(self.temporary.name)
        for name in sheet.listed_files(VERSION):
            (self.directory / name).write_text(name, encoding="utf-8")

    def tearDown(self):
        """Remove the files."""
        self.temporary.cleanup()

    def cin_4_8_sheet_lists_every_file_with_its_sum(self):
        """Archives, bills and image, in order, with the size and the SHA-256 of each."""
        document = sheet.sheet(self.directory, VERSION, COMMIT, "sha256:" + "a" * 64)
        self.assertEqual([entry["name"] for entry in document["files"]], [
            f"accipiter-{VERSION}-{end}" for end in (
                "linux-x86-64.cdx.json", "linux-x86-64.oci.tar", "linux-x86-64.tar.gz",
                "macos-arm64.cdx.json", "macos-arm64.tar.gz", "macos-x86-64.cdx.json",
                "macos-x86-64.tar.gz", "windows-x86-64.cdx.json", "windows-x86-64.zip")])
        for entry in document["files"]:
            content = entry["name"].encode()
            self.assertEqual((entry["sha256"], entry["size"]),
                             (hashlib.sha256(content).hexdigest(), len(content)))

    def cin_4_8_sheet_states_only_what_the_version_has(self):
        """What Accipiter has no key for is null, and the backup is a stopped copy."""
        document = sheet.sheet(self.directory, VERSION, COMMIT, "sha256:" + "a" * 64)
        bindings = document["configuration"]["bindings"]
        self.assertIsNone(bindings["role_mapping"])
        self.assertIsNone(bindings["language"])
        self.assertIsNone(bindings["issuer_keys"]["client_secret"])
        self.assertEqual(document["backup"], {"method": "stopped_copy"})
        self.assertEqual(document["source"]["tag"], f"v{VERSION}")
        self.assertIn("accipiter.receipt", [entry["name"] for entry in document["provides"]])

    def cin_4_8_sheet_declares_the_optional_bindings_of_c6_1_1(self):
        """The claim of the scopes, the place of Mergus and plain HTTP on one computer."""
        document = sheet.sheet(self.directory, VERSION, COMMIT, "sha256:" + "a" * 64)
        self.assertEqual(document["delivery_contract"], "1.1")
        bindings = document["configuration"]["bindings"]
        self.assertEqual(bindings["issuer_keys"]["scope_claim"], "scope_claim")
        self.assertEqual(bindings["peer_places"],
                         [{"module": "mergus", "place": "gold", "key": "mergus.location"}])
        self.assertIs(bindings["loopback_http"], True)

    def cin_4_8_sheet_of_another_version_fails(self):
        """The facts of one version are never published for the next one unreviewed."""
        with self.assertRaisesRegex(commands.ReleaseError, "does not describe"):
            sheet.sheet(self.directory, "9.9.9", COMMIT, "sha256:" + "a" * 64)

    def cin_4_8_checksums_are_sorted_by_name(self):
        """The format of `sha256sum`, sorted by the bytes of the names."""
        names = [f"accipiter-{VERSION}-macos-arm64.tar.gz", f"accipiter-{VERSION}-linux-x86-64.oci.tar"]
        lines = sheet.checksums(self.directory, names).splitlines()
        self.assertEqual([line.split("  ")[1] for line in lines], sorted(names))
        self.assertEqual(lines[0].split("  ")[0], hashlib.sha256(names[1].encode()).hexdigest())

    def released(self):
        """Fill the directory with every file of a signed release."""
        for name in assets.expected_names(VERSION):
            (self.directory / name).write_text(name, encoding="utf-8")

    def cin_4_3_every_file_of_the_release_is_attached(self):
        """Delivery files, one bundle for each, contracts, OpenAPI, traceability and matrix."""
        self.released()
        names = [path.name for path in assets.assets(self.directory, VERSION)]
        for name in sheet.signed_files(VERSION):
            self.assertIn(f"{name}.sigstore.json", names)
        for name in ("openapi.yaml", "traceability.md", "compatibility-matrix.json",
                     f"accipiter-{VERSION}-release.json", f"accipiter-{VERSION}-sha256sums.txt"):
            self.assertIn(name, names)
        self.assertNotIn("SHA256SUMS", names)

    def api_8_3_every_contract_schema_is_attached(self):
        """Every file of `spec/contracts/schemas/` is an asset of the release."""
        self.released()
        names = [path.name for path in assets.assets(self.directory, VERSION)]
        schemas = [path.name for path in sheet.CONTRACTS.iterdir()]
        self.assertTrue(schemas)
        self.assertLessEqual(set(schemas), set(names))

    def cin_4_4_missing_or_unexpected_file_attaches_nothing(self):
        """A release with a file too few or too many is not published."""
        self.released()
        extra = self.directory / "SHA256SUMS"
        extra.write_text("", encoding="utf-8")
        with self.assertRaisesRegex(commands.ReleaseError, "unexpected SHA256SUMS"):
            assets.assets(self.directory, VERSION)
        extra.unlink()
        (self.directory / "compatibility-matrix.md").unlink()
        with self.assertRaisesRegex(commands.ReleaseError, "missing compatibility-matrix.md"):
            assets.assets(self.directory, VERSION)


if __name__ == "__main__":
    unittest.main()
