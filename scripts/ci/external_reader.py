"""Read exported files with a program that is not Accipiter: pyarrow (RCP-7, JOB-5.2a).

pyarrow is a package of the tests: `reader_requirements.txt` pins it by hash, and it is installed in
the ignored directory `target/external-reader/`, never in the system. `read_exported.py` reads the
files with it, and its output, one JSON document, is the output of this program.

Without network access the first installation fails. Outside CI that prints one `skip` line and
exits 0, as `fetch_upstream.py` does; with `CI` set it fails, since in CI the reading is required.

Usage: external_reader.py <file> [<file> ...]
"""
import os
import pathlib
import shutil
import subprocess
import sys
import venv

import attempts
import workspace

HERE = pathlib.Path(__file__).resolve().parent
REQUIREMENTS = HERE / "reader_requirements.txt"
READER = HERE / "read_exported.py"
DESTINATION = workspace.REPOSITORY_ROOT / "target" / "external-reader"
# The copy of the requirements that says which ones an environment holds, whole.
INSTALLED = "installed.txt"


class ReaderError(Exception):
    """A reader that cannot be installed as pinned."""


def interpreter(destination):
    """Return the interpreter of the environment in `destination`."""
    windows = sys.platform == "win32"
    return destination / ("Scripts/python.exe" if windows else "bin/python")


def pip(destination, requirements):
    """Install `requirements` in the environment in `destination`: wheels with their hash only."""
    command = [
        str(interpreter(destination)), "-I", "-m", "pip", "install", "--quiet", "--no-input",
        "--disable-pip-version-check", "--require-hashes", "--no-deps", "--only-binary", ":all:",
        "--requirement", str(requirements),
    ]
    completed = subprocess.run(command, capture_output=True, text=True, check=False)
    if completed.returncode != 0:
        raise ReaderError(" ".join((completed.stdout + completed.stderr).split()))


def install(destination, requirements, installer=pip):
    """Install `requirements` in an environment in `destination`, unless it holds them already."""
    pinned = requirements.read_text(encoding="utf-8")
    installed = destination / INSTALLED
    if installed.is_file() and installed.read_text(encoding="utf-8") == pinned:
        return
    shutil.rmtree(destination, ignore_errors=True)
    venv.create(destination, with_pip=True)
    attempts.attempt(
        lambda: installer(destination, requirements),
        again=lambda error: isinstance(error, ReaderError) and "hash" not in str(error).lower(),
    )
    installed.write_text(pinned, encoding="utf-8")


def main(files):
    """Entry point."""
    try:
        install(DESTINATION, REQUIREMENTS)
    except (ReaderError, OSError, subprocess.SubprocessError) as error:
        if os.environ.get("CI"):
            print(f"FAIL external-reader\n{error}", file=sys.stderr)
            return 1
        print(f"skip external-reader ({error})")
        return 0
    command = [str(interpreter(DESTINATION)), "-I", str(READER), *files]
    return subprocess.run(command, check=False).returncode


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
