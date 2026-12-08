"""Run one check of the justfile and print one line, `ok <name>` or `FAIL <name>` (FLU-13.5).

Usage: run.py <name> <command> [<command> ...]. Each command is one quoted string; the commands
run in order and the first that fails stops the check. Only a failure prints the output of the
command that failed.

When the environment variable `CHECK_LOG_DIRECTORY` names a directory, the output of every
command that ran is also kept in `<directory>/<name>.log`, so that CI can count the tests of the
check without printing them (CIN-5.2).
"""
import os
import pathlib
import shlex
import subprocess
import sys

LOG_DIRECTORY_VARIABLE = "CHECK_LOG_DIRECTORY"


def keep_output(log_directory, name, outputs):
    """Write the outputs of the commands of a check into `<log_directory>/<name>.log`."""
    directory = pathlib.Path(log_directory)
    directory.mkdir(parents=True, exist_ok=True)
    (directory / f"{name}.log").write_text("".join(outputs), encoding="utf-8")


def run_check(name, commands, log_directory=None):
    """Run the commands of one check; return the exit code and the lines to print."""
    outputs, result = [], (0, [f"ok {name}"])
    for command in commands:
        completed = subprocess.run(
            shlex.split(command),
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            check=False,
        )
        outputs.append(completed.stdout)
        if completed.returncode != 0:
            result = (1, [f"FAIL {name}", completed.stdout.rstrip("\n")])
            break
    if log_directory:
        keep_output(log_directory, name, outputs)
    return result


def main(arguments):
    """Entry point."""
    if len(arguments) < 2:
        print("usage: run.py <name> <command> [<command> ...]", file=sys.stderr)
        return 2
    log_directory = os.environ.get(LOG_DIRECTORY_VARIABLE)
    code, lines = run_check(arguments[0], arguments[1:], log_directory)
    print("\n".join(line for line in lines if line))
    return code


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
