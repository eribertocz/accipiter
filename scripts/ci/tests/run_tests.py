"""Run the unit tests of the checks under `scripts/ci/`.

Test methods are named after the rule they cover (CFS-4.2), for example `eng_2_1_cycle_fails`,
so the loader selects methods whose name starts with a rule identifier instead of `test`.
"""
import pathlib
import re
import sys
import unittest

TESTS = pathlib.Path(__file__).resolve().parent
RULE_NAME = re.compile(r"^[a-z]{3}_\d+_\d+[a-z]?_\w+$")


class RuleTestLoader(unittest.TestLoader):
    """A loader that collects the test methods named after a rule identifier."""

    def getTestCaseNames(self, testCaseClass):
        """Return the rule-named methods of a test case class, sorted."""
        return sorted(
            name
            for name in dir(testCaseClass)
            if RULE_NAME.match(name) and callable(getattr(testCaseClass, name))
        )


def main():
    """Entry point: run every test module and return 1 if any test fails."""
    sys.path.insert(0, str(TESTS.parent))
    suite = RuleTestLoader().discover(str(TESTS), pattern="test_*.py", top_level_dir=str(TESTS))
    result = unittest.TextTestRunner(verbosity=0).run(suite)
    return 0 if result.wasSuccessful() and result.testsRun > 0 else 1


if __name__ == "__main__":
    sys.exit(main())
