"""Count the tests of one platform's test run, for its row of the compatibility matrix (CIN-5.2).

Usage: count_tests.py --log <test output> --platform <platform> --output <directory>

The log is the output of `cargo test`. Every `test result:` line adds its passed tests to the
passed count and its passed and failed tests to the total; ignored tests did not run and are not
counted. The counts are written to `<directory>/<platform>.json` as
`{"tests_passed": <n>, "tests_total": <n>}`. A log without any `test result:` line counts
nothing, so the script fails and writes nothing.
"""
import json
import pathlib
import re
import sys

RESULT_LINE = re.compile(
    r"^test result: (?:ok|FAILED)\. (?P<passed>\d+) passed; (?P<failed>\d+) failed;", re.MULTILINE
)
USAGE = "usage: count_tests.py --log <test output> --platform <platform> --output <directory>"


def count(text):
    """Return the tests passed and the tests run of a `cargo test` output, or None."""
    lines = list(RESULT_LINE.finditer(text))
    if not lines:
        return None
    passed = sum(int(line.group("passed")) for line in lines)
    failed = sum(int(line.group("failed")) for line in lines)
    return passed, passed + failed


def main(arguments):
    """Entry point: print one line; return 1 if the log holds no test result."""
    if len(arguments) != 6 or arguments[0::2] != ["--log", "--platform", "--output"]:
        print(USAGE, file=sys.stderr)
        return 2
    log, platform, directory = arguments[1::2]
    try:
        counted = count(pathlib.Path(log).read_text(encoding="utf-8", errors="replace"))
    except OSError as error:
        print(f"FAIL count-tests\nno test log: {type(error).__name__}")
        return 1
    if counted is None:
        print("FAIL count-tests\nthe test log holds no test result")
        return 1
    output = pathlib.Path(directory)
    output.mkdir(parents=True, exist_ok=True)
    document = {"tests_passed": counted[0], "tests_total": counted[1]}
    (output / f"{platform}.json").write_text(json.dumps(document) + "\n", encoding="utf-8")
    print(f"ok count-tests ({counted[0]}/{counted[1]})")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
