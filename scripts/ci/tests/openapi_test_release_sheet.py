"""Tests of the release sheet against the schema of `ornis` (CIN-4.8). They need `jsonschema`, so
they run from the recipe `just openapi`."""
import pathlib
import tempfile
import unittest

import commands
import sheet

VERSION = commands.workspace_version()


class ReleaseSheetSchemaTests(unittest.TestCase):
    """The sheet that `delivery/release-sheet.toml` gives."""

    def setUp(self):
        """Make the sheet of invented files."""
        with tempfile.TemporaryDirectory() as directory:
            for name in sheet.listed_files(VERSION):
                (pathlib.Path(directory) / name).write_text(name, encoding="utf-8")
            self.document = sheet.sheet(pathlib.Path(directory), VERSION, "0" * 40,
                                        "sha256:" + "a" * 64)

    def cin_4_8_sheet_matches_the_schema(self):
        """The generated sheet is valid."""
        sheet.check_schema(self.document)

    def cin_4_8_invalid_sheet_fails(self):
        """A field that the contract does not know, or a missing one, stops the release."""
        with self.assertRaisesRegex(commands.ReleaseError, "homepage"):
            sheet.check_schema({**self.document, "homepage": "https://example.test"})
        del self.document["resources"]
        with self.assertRaisesRegex(commands.ReleaseError, "resources"):
            sheet.check_schema(self.document)


if __name__ == "__main__":
    unittest.main()
