"""Unit tests of the `size` check (ENG-3.5)."""
import unittest

import check_size
import workspace
from fixtures import fixture

LIBRARY = "crates/accipiter-contracts/src/lib.rs"


def messages(case):
    """Return the violations reported for one size fixture."""
    return check_size.violations(fixture("size", case))


class SizeTests(unittest.TestCase):
    """Cases 4 and 5 of `spec/engineering/standards.md`, and the counting of tests."""

    def eng_3_5_file_of_401_lines_without_exception_fails(self):
        """Case 4: a 401-line file without an exception fails."""
        self.assertEqual(
            messages("lines-401"),
            [f"ENG-3.5: {LIBRARY} has 401 lines of code, over 400, with no exception"],
        )

    def eng_3_5_file_of_601_lines_with_exception_fails(self):
        """Case 5: a 601-line file with an exception fails."""
        self.assertEqual(
            messages("lines-601-with-exception"),
            [f"ENG-3.5: {LIBRARY} has 601 lines; no file exceeds 600"],
        )

    def eng_3_5_file_of_400_lines_passes(self):
        """A 400-line file passes."""
        self.assertEqual(messages("lines-400"), [])

    def eng_3_5_file_of_401_lines_with_exception_passes(self):
        """A file listed in `size-exceptions.toml` may exceed 400 lines."""
        self.assertEqual(messages("lines-401-with-exception"), [])

    def eng_3_5_test_module_not_counted(self):
        """Lines from `#[cfg(test)]` on do not count toward the 400 lines."""
        self.assertEqual(messages("tests-not-counted"), [])

    def eng_3_5_tests_directory_not_counted(self):
        """A file under a `tests` directory does not count toward the 400 lines."""
        self.assertEqual(messages("tests-directory"), [])

    def eng_3_5_silenced_function_without_exception_fails(self):
        """Silencing `too_many_lines` on a function not listed fails."""
        self.assertEqual(
            messages("function-silenced-without-exception"),
            [f"ENG-3.5: {LIBRARY} silences too_many_lines on long_function with no exception"],
        )

    def eng_3_5_silenced_function_with_exception_passes(self):
        """Silencing `too_many_lines` on a listed function passes."""
        self.assertEqual(messages("function-silenced-with-exception"), [])

    def eng_3_5_real_workspace_passes(self):
        """The workspace of this repository meets the limits."""
        self.assertEqual(check_size.violations(workspace.REPOSITORY_ROOT), [])


if __name__ == "__main__":
    unittest.main()
