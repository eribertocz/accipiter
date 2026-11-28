"""Unit tests of the one-line output of the justfile checks (FLU-13.5)."""
import sys
import unittest

import run

PYTHON = sys.executable.replace("\\", "/")


class RunTests(unittest.TestCase):
    """Each check prints `ok <name>` or `FAIL <name>`; only failures print their detail."""

    def flu_13_5_success_prints_one_line(self):
        """A passing check prints only `ok <name>`."""
        command = f'"{PYTHON}" -c "print(\'noise\')"'
        self.assertEqual(run.run_check("format", [command]), (0, ["ok format"]))

    def flu_13_5_failure_prints_detail(self):
        """A failing check prints `FAIL <name>` and the output of the failing command."""
        command = f'"{PYTHON}" -c "import sys; print(\'detail\'); sys.exit(3)"'
        self.assertEqual(run.run_check("lint", [command]), (1, ["FAIL lint", "detail"]))

    def flu_13_5_first_failure_stops(self):
        """The commands of a check run in order and the first failure stops the check."""
        failing = f'"{PYTHON}" -c "import sys; sys.exit(1)"'
        never = f'"{PYTHON}" -c "print(\'never\')"'
        self.assertEqual(run.run_check("test", [failing, never]), (1, ["FAIL test", ""]))


if __name__ == "__main__":
    unittest.main()
