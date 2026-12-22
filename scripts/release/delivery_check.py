"""Run the delivery check of `ornis` on the files of a release (CIN-4.9).

Usage: delivery_check.py --files <directory> --report <file> [--dry-run]

`ornis-delivery` is downloaded from its release, pinned by version and SHA-256. A release passes
only when the check exits 0. With `--dry-run` nothing is signed: it passes only when the findings
are exactly one missing signature for each file that a release signs.
"""
import argparse
import io
import json
import pathlib
import subprocess
import sys
import tarfile
import tempfile

import sheet
from commands import ReleaseError, workspace_version
from image import digest_of, fetch

VERSION = "0.1.1"
SHA256 = "a439db2ae5880a16550d3aa91e88a7d369a253f3a7d832c43dccfc6c6b5d4b9a"
ADDRESS = (f"https://github.com/eribertocz/ornis/releases/download/v{VERSION}/"
           f"ornis-{VERSION}-linux-x86-64.tar.gz")
MISSING_SIGNATURE = "ORN_DLV_SIGNATURE_MISSING"


def install(directory, read=fetch):
    """Download the pinned archive of `ornis-delivery` and unpack it; return the program."""
    content = read(ADDRESS)
    if digest_of(content) != f"sha256:{SHA256}":
        raise ReleaseError(f"CIN-4.9: ornis {VERSION} has another SHA-256 than the pinned one")
    with tarfile.open(fileobj=io.BytesIO(content)) as archive:
        archive.extractall(directory, filter="data")
    return directory / "ornis-delivery"


def dry_run_problems(status, report, signed):
    """Return what a dry run found besides one missing signature for each file to sign."""
    found = [json.dumps(finding) for finding in report["findings"]
             if finding["code"] != MISSING_SIGNATURE]
    unsigned = sorted(finding["file"] for finding in report["findings"]
                      if finding["code"] == MISSING_SIGNATURE)
    expected = sorted(name + sheet.BUNDLE_SUFFIX for name in signed)
    if unsigned != expected:
        found.append(f"the missing signatures are {unsigned}, expected {expected}")
    if status != 1:
        found.append(f"ornis-delivery exited {status}, expected 1")
    return found


def release_problems(status, report):
    """Return what the check of a signed release found."""
    found = [json.dumps(finding) for finding in report["findings"]]
    return found if status == 0 else [*found, f"ornis-delivery exited {status}, expected 0"]


def main(arguments):
    """Entry point."""
    parser = argparse.ArgumentParser(description="Run the delivery check of ornis.")
    parser.add_argument("--files", type=pathlib.Path, required=True)
    parser.add_argument("--report", type=pathlib.Path, required=True)
    parser.add_argument("--dry-run", action="store_true")
    given = parser.parse_args(arguments)
    given.report.unlink(missing_ok=True)
    try:
        with tempfile.TemporaryDirectory() as directory:
            program = install(pathlib.Path(directory))
            command = [program, "check", given.files, "--report", given.report]
            status = subprocess.run(command, check=False).returncode
        if not given.report.is_file():
            raise ReleaseError(f"CIN-4.9: ornis-delivery exited {status} without a report")
        report = json.loads(given.report.read_text(encoding="utf-8"))
        if given.dry_run:
            signed = sheet.signed_files(workspace_version())
            problems = dry_run_problems(status, report, signed)
        else:
            problems = release_problems(status, report)
        if problems:
            raise ReleaseError("\n".join(f"CIN-4.9: {problem}" for problem in problems))
    except ReleaseError as error:
        print(f"FAIL delivery-check\n{error}")
        return 1
    print("ok delivery-check")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
