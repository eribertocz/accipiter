"""Run the unit tests of the scripts under `scripts/ci/` and `scripts/release/`.

Test methods are named after the rule they cover (CFS-4.2), for example `eng_2_1_cycle_fails`,
so the loader selects methods whose name starts with a rule identifier instead of `test`.

Usage: run_tests.py [<pattern>]. The pattern selects the test modules and defaults to `test_*.py`.
The tests of the `openapi` check need third-party packages and run with `openapi_test*.py`, from
the recipe `just openapi`.
"""
import pathlib
import re
import sys
import unittest

TESTS = pathlib.Path(__file__).resolve().parent
RULE_NAME = re.compile(r"^[a-z]{3}_\d+_\d+[a-z]?_\w+$")
DEFAULT_PATTERN = "test_*.py"


class RuleTestLoader(unittest.TestLoader):
    """A loader that collects the test methods named after a rule identifier."""

    def getTestCaseNames(self, testCaseClass):
        """Return the rule-named methods of a test case class, sorted."""
        return sorted(
            name
            for name in dir(testCaseClass)
            if RULE_NAME.match(name) and callable(getattr(testCaseClass, name))
        )


def main(arguments):
    """Entry point: run the test modules of the pattern and return 1 if any test fails."""
    pattern = arguments[0] if arguments else DEFAULT_PATTERN
    sys.path[:0] = [str(TESTS.parent), str(TESTS.parent.parent / "release")]
    suite = RuleTestLoader().discover(str(TESTS), pattern=pattern, top_level_dir=str(TESTS))
    result = unittest.TextTestRunner(verbosity=0).run(suite)
    return 0 if result.wasSuccessful() and result.testsRun > 0 else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
