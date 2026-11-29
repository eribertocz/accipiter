"""Unit tests of the `error-registry` check (ERR-1.2, ERR-1.10)."""
import contextlib
import io
import pathlib
import shutil
import tempfile
import unittest

import check_error_registry
import workspace
from fixtures import fixture

BASE = fixture("error-registry")


class ErrorRegistryTests(unittest.TestCase):
    """errors.md case 4: a search for codes in the source code finds none outside the registry."""

    def err_1_2_registry_code_passes(self):
        """A code of the registry passes."""
        self.assertEqual(check_error_registry.violations(BASE), [])

    def err_1_2_code_outside_the_registry_fails(self):
        """A code outside the registry fails, with its file and line."""
        unknown = "ACC" + "_INVENTED_CODE"
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory) / "repository"
            shutil.copytree(BASE, root)
            source = root / "crates" / "accipiter-x" / "src" / "extra.rs"
            text = f'//! Invented.\n\nconst CODE: &str = "{unknown}";\n'
            source.write_text(text, encoding="utf-8")
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                code = check_error_registry.main(["--root", str(root)])
        self.assertEqual(code, 1)
        self.assertEqual(
            output.getvalue().splitlines(),
            [f"ERR-1.2: crates/accipiter-x/src/extra.rs:3: {unknown} is not in the registry"],
        )

    def run_with_source(self, text):
        """Run the check on the fixture with one more source file; return its code and lines."""
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory) / "repository"
            shutil.copytree(BASE, root)
            source = root / "crates" / "accipiter-x" / "src" / "extra.rs"
            source.write_text(text, encoding="utf-8")
            output = io.StringIO()
            with contextlib.redirect_stdout(output):
                code = check_error_registry.main(["--root", str(root)])
        return code, output.getvalue().splitlines()

    def err_1_10_code_without_a_message_fails(self):
        """A registry code with no message in the ERR-1.10 table fails, with its file and line."""
        unnamed = "ACC" + "_NOT_YET_AVAILABLE"
        code, lines = self.run_with_source(f'//! Invented.\n\nconst CODE: &str = "{unnamed}";\n')
        self.assertEqual(code, 1)
        self.assertEqual(
            lines,
            [
                f"ERR-1.10: crates/accipiter-x/src/extra.rs:3: {unnamed} has no message in "
                "spec/behavior/errors.md"
            ],
        )

    def err_1_10_exact_identity_code_without_a_message_passes(self):
        """An exact identity code of IDN-11.4 needs no message."""
        exact = "ACC" + "_IDN_TOKEN_EXPIRED"
        code, lines = self.run_with_source(f'//! Invented.\n\nconst CODE: &str = "{exact}";\n')
        self.assertEqual((code, lines), (0, []))

    def err_1_10_event_only_code_without_a_message_passes(self):
        """A code whose class starts with `None: it is an event` needs no message."""
        event = "ACC" + "_IDN_SCOPE_ABOVE_CEILING"
        code, lines = self.run_with_source(f'//! Invented.\n\nconst CODE: &str = "{event}";\n')
        self.assertEqual((code, lines), (0, []))

    def err_1_10_a_class_that_only_mentions_an_event_needs_a_message(self):
        """A class that only mentions an event, without starting with it, still needs a message."""
        mentioned = "ACC" + "_CCH_PURGED"
        code, lines = self.run_with_source(
            f'//! Invented.\n\nconst CODE: &str = "{mentioned}";\n'
        )
        self.assertEqual(code, 1)
        self.assertEqual(
            lines,
            [
                f"ERR-1.10: crates/accipiter-x/src/extra.rs:3: {mentioned} has no message in "
                "spec/behavior/errors.md"
            ],
        )

    def err_1_10_missing_errors_file_fails(self):
        """Without `spec/behavior/errors.md` no code has a message, so an emitted code fails."""
        with tempfile.TemporaryDirectory() as directory:
            root = pathlib.Path(directory) / "repository"
            shutil.copytree(BASE, root)
            (root / "spec" / "behavior" / "errors.md").unlink()
            messages = check_error_registry.violations(root)
        self.assertEqual(len(messages), 1)
        self.assertTrue(messages[0].startswith("ERR-1.10: crates/accipiter-x/src/lib.rs:4:"))

    def err_1_2_real_repository_passes(self):
        """The source code of this repository emits only codes of the registry."""
        self.assertEqual(check_error_registry.violations(workspace.REPOSITORY_ROOT), [])


if __name__ == "__main__":
    unittest.main()
