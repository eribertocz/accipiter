"""Unit tests of the `error-registry` check (ERR-1.2)."""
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

    def err_1_2_real_repository_passes(self):
        """The source code of this repository emits only codes of the registry."""
        self.assertEqual(check_error_registry.violations(workspace.REPOSITORY_ROOT), [])


if __name__ == "__main__":
    unittest.main()
