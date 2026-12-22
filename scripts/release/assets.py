"""List every file that a release attaches, and refuse any other (CIN-4.3 step 5, CIN-4.4).

Usage: assets.py <directory> <version>

The directory holds the assembled files and their Sigstore bundles. It must have each delivery
file of CIN-4.8 with its bundle, every contract schema (API-8.3), `openapi.yaml`, the
traceability table (TST-1.4) and the compatibility matrix (CIN-5), and nothing else. It prints
one path per line. A missing or unexpected file fails, so nothing is attached.
"""
import pathlib
import sys

import sheet
from assemble import OPENAPI
from commands import ReleaseError

GENERATED = ("traceability.md", "compatibility-matrix.json", "compatibility-matrix.md")


def expected_names(version):
    """Return the name of every file of the release, sorted."""
    signed = sheet.signed_files(version)
    contracts = [path.name for path in sheet.CONTRACTS.iterdir()]
    bundles = [name + sheet.BUNDLE_SUFFIX for name in signed]
    return sheet.by_bytes([*signed, *bundles, *contracts, OPENAPI.name, *GENERATED])


def assets(directory, version):
    """Return the path of every file of the release, after checking that there is no other."""
    expected = expected_names(version)
    held = {path.name for path in directory.iterdir()}
    problems = [f"CIN-4.4: missing {name}" for name in expected if name not in held]
    problems += [f"CIN-4.4: unexpected {name}" for name in sorted(held.difference(expected))]
    if problems:
        raise ReleaseError("\n".join(problems))
    return [directory / name for name in expected]


def main(arguments):
    """Entry point."""
    if len(arguments) != 2:
        print(__doc__.split("\n\n")[1], file=sys.stderr)
        return 2
    try:
        listed = assets(pathlib.Path(arguments[0]), arguments[1])
    except ReleaseError as error:
        print(f"FAIL release-assets\n{error}")
        return 1
    print("\n".join(str(path) for path in listed))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
