"""Run one check of the justfile and print one line, `ok <name>` or `FAIL <name>` (FLU-13.5).

Usage: run.py <name> <command> [<command> ...]. Each command is one quoted string; the commands
run in order and the first that fails stops the check. Only a failure prints the output of the
command that failed.
"""
import shlex
import subprocess
import sys


def run_check(name, commands):
    """Run the commands of one check; return the exit code and the lines to print."""
    for command in commands:
        completed = subprocess.run(
            shlex.split(command),
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            check=False,
        )
        if completed.returncode != 0:
            return 1, [f"FAIL {name}", completed.stdout.rstrip("\n")]
    return 0, [f"ok {name}"]


def main(arguments):
    """Entry point."""
    if len(arguments) < 2:
        print("usage: run.py <name> <command> [<command> ...]", file=sys.stderr)
        return 2
    code, lines = run_check(arguments[0], arguments[1:])
    print("\n".join(line for line in lines if line))
    return code


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
