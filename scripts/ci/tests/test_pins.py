"""Unit tests of where a pinned SHA-256 comes from (CIN-1.14), with invented lists: nothing is
downloaded and nothing is signed."""
import contextlib
import io
import pathlib
import tempfile
import unittest

import check_pins
import release_sums
import workspace

DIGEST, OTHER = "ab" * 32, "cd" * 32
LIST = f"{DIGEST}  ornis-0.2.3-linux-x86-64.tar.gz\n{OTHER}  release-sheet-1.schema.json\n"
PIN = check_pins.Pin("a.py", "ornis", "0.2.3", "ornis-0.2.3-linux-x86-64.tar.gz", DIGEST)
ADDRESS = "https://extensions.duckdb.org/v2.0.1/linux_amd64/ducklake.duckdb_extension.gz"
NOTE = "# taken from https://extensions.duckdb.org/v2.0.1/ on 2026-12-17\n"
ENTRY = f"ducklake linux_amd64 {DIGEST} {ADDRESS}\n"


class ReleaseSumsTest(unittest.TestCase):
    """The list of sums of a release, read only once its signature is verified."""

    def sums(self, content=LIST, status=0, name="ornis", version="0.2.3"):
        """Take the sums of a release whose verification ends with `status`; keep its command."""
        self.commands, self.read = [], []

        def read(address):
            self.read.append(address)
            return b"{}" if address.endswith(".json") else content.encode()

        def execute(command):
            self.commands.append(command)
            path = pathlib.Path(command[3])
            self.assertEqual(path.read_bytes(), content.encode())
            return status, "" if status == 0 else "Error: verifying with issuer\n"

        return release_sums.verified_sums(name, version, read, execute)

    def cin_1_14_the_signature_is_that_of_the_repository_its_workflow_and_the_tag(self):
        self.assertEqual(self.sums()["ornis-0.2.3-linux-x86-64.tar.gz"], DIGEST)
        address = ("https://github.com/eribertocz/ornis/releases/download/v0.2.3/"
                   "ornis-0.2.3-sha256sums.txt")
        self.assertEqual(self.read, [address, address + ".sigstore.json"])
        (command,) = self.commands
        said = dict(zip(command[4:-1:2], command[5:-1:2]))
        self.assertEqual(said["--repo"], "eribertocz/ornis")
        self.assertEqual(said["--signer-workflow"],
                         "eribertocz/ornis/.github/workflows/release.yml")
        self.assertEqual(said["--source-ref"], "refs/tags/v0.2.3")

    def cin_1_14_a_list_that_is_not_signed_gives_no_sum(self):
        with self.assertRaisesRegex(release_sums.SumsError, "eribertocz/ornis did not sign"):
            self.sums(status=1)

    def cin_1_14_a_publisher_without_a_signed_list_gives_no_sum(self):
        for name, version in (("duckdb", "2.0.1"), ("ornis", "latest"), ("ornis", "0.2.3/..")):
            with self.assertRaises(release_sums.SumsError):
                self.sums(name=name, version=version)
            self.assertEqual(self.read, [])

    def cin_1_14_what_is_not_a_list_gives_no_sum(self):
        for content in ("", "<html>\n", f"{DIGEST}  a\n{OTHER}  a\n", f"{DIGEST[1:]}  a\n"):
            with self.assertRaises(release_sums.SumsError):
                self.sums(content=content)


class PinsTest(unittest.TestCase):
    """Each pin has a signed list, or is one of the exceptions with its note."""

    def cin_1_14_a_pin_of_the_signed_list_passes(self):
        asked = []
        found = check_pins.unproved(
            [PIN, PIN], lambda *release: asked.append(release) or {PIN.file: DIGEST})
        self.assertEqual((found, asked), ([], [("ornis", "0.2.3")]))

    def cin_1_14_a_changed_pin_and_a_changed_list_fail(self):
        expected = ["a.py: CIN-1.14: the pin of ornis-0.2.3-linux-x86-64.tar.gz is not the one of "
                    "the signed list of ornis 0.2.3"]
        for pin, sums in ((PIN._replace(digest=OTHER), {PIN.file: DIGEST}),
                          (PIN, {PIN.file: OTHER}), (PIN, {"other": DIGEST})):
            self.assertEqual(check_pins.unproved([pin], lambda *_, sums=sums: sums), expected)

    def cin_1_14_a_list_signed_by_another_fails_once(self):
        def refused(*_):
            raise release_sums.SumsError("CIN-1.14: not signed")

        self.assertEqual(check_pins.unproved([PIN, PIN], refused), ["a.py: CIN-1.14: not signed"])

    def cin_1_14_the_programs_of_other_releases_are_among_the_pins(self):
        pins = check_pins.signed_pins()
        self.assertEqual([pin.publisher for pin in pins], ["accipiter"] * 4 + ["ornis"])
        self.assertEqual({pin.where for pin in pins}, set(check_pins.SIGNED_FILES))

    def cin_1_14_an_exception_says_its_source_and_its_day(self):
        self.assertEqual(check_pins.exceptions_without_origin(NOTE + ENTRY + ENTRY), [])
        split = NOTE.replace(" on ", "\n# on ")
        self.assertEqual(check_pins.exceptions_without_origin(split + ENTRY), [])
        for note in ("", "# taken from the address of each line\n",
                     NOTE.replace(" on 2026-12-17", ""), NOTE.replace("12-17", "13-17"),
                     NOTE.replace("from https://extensions.duckdb.org/v2.0.1/ ", ""),
                     NOTE + ENTRY + "# another list\n"):
            (found,) = check_pins.exceptions_without_origin(note + ENTRY)
            self.assertIn("says where it was taken from and on what day", found)
        (found,) = check_pins.exceptions_without_origin(NOTE.replace("v2.0.1", "v2.0.2") + ENTRY)
        self.assertIn("and its note says", found)

    def cin_1_14_only_the_exceptions_by_name_need_no_signed_list(self):
        ornis = "https://github.com/eribertocz/ornis/releases/download/v0.2.3/ornis.tar.gz"
        for entry in (ENTRY.replace("ducklake linux", "spatial linux"),
                      ENTRY.replace(ADDRESS, ornis),
                      f"ornis linux_amd64 {DIGEST} {ornis}\n"):
            note = f"# taken from {entry.split()[-1]} on 2026-12-17\n"
            (found,) = check_pins.exceptions_without_origin(note + entry)
            self.assertIn("is not one of the exceptions", found)
        for publisher in release_sums.PUBLISHERS:
            self.assertNotIn(publisher, check_pins.EXCEPTIONS)

    def cin_1_14_a_pin_in_any_other_program_fails(self):
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory)
            (root / "scripts" / "ci").mkdir(parents=True)
            program = root / "scripts" / "ci" / "fetch.py"
            program.write_text(f'IMAGE = "a@sha256:{DIGEST}"\nSUM = "{DIGEST}"\n', encoding="utf-8")
            self.assertEqual(check_pins.pins_elsewhere(root), [
                "scripts/ci/fetch.py:2: CIN-1.14: a pin with neither a signed list nor an "
                "exception"])

    def cin_1_14_what_the_repository_says_of_its_pins_is_whole(self):
        self.assertEqual(check_pins.written_problems(workspace.REPOSITORY_ROOT), [])

    def cin_1_14_a_failure_is_printed_with_status_1(self):
        def refused(*_):
            raise release_sums.SumsError("CIN-1.14: not signed")

        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            status = check_pins.main([], refused)
        self.assertEqual(status, 1)
        self.assertTrue(output.getvalue().startswith("FAIL pins\n"))


if __name__ == "__main__":
    unittest.main()
