"""Fetch the release binaries of the previous version for the coexistence test (TST-2.14).

The test of ADM-8.3 runs a replica of the previous version beside one built from the branch. This
script downloads the archive of that version for this platform from this repository's GitHub
release. It checks the SHA-256 of the archive against the one pinned here, which is the one the
release publishes, before it opens the archive or anything can run. Then it writes the two
programs (`accipiter` and `accipiter-worker`), executable, side by side into the ignored directory
`target/previous-release/<version>/bin/`, as an installer unpacks them (OPS-1.1). Nothing is built
from source and nothing is committed.

An archive with another SHA-256 fails, and so does one that lacks a program. An unreachable release
prints one `skip` line and exits 0, or fails when `CI` is set.

Usage: fetch_previous_release.py [--root <repository>]
"""
import hashlib
import io
import os
import platform as host
import sys
import tarfile
import urllib.error
import urllib.request
import zipfile

import attempts
import workspace

# The version the coexistence test runs beside the branch, and its tag: the last release before the
# version in progress (ADM-8.3). A new minor version changes it, together with the pinned sums.
PREVIOUS_VERSION = "0.7.0"
PREVIOUS_TAG = f"v{PREVIOUS_VERSION}"
# This repository's releases; the release assets are public.
RELEASES = "https://github.com/eribertocz/accipiter/releases/download"
TIMEOUT_SECONDS = 120
# The programs of an archive, without the suffix they have on Windows.
PROGRAMS = ("accipiter", "accipiter-worker")
# The archive of each platform of TEC-1.5: the suffix of its name and its SHA-256, as
# `accipiter-0.7.0-sha256sums.txt` of the release lists it.
ARCHIVES = {
    "linux-x86-64": (
        ".tar.gz", "e094cf476703f88912cf73498bf91e415212f139fcaf044aa21ff2b917b54783"),
    "macos-x86-64": (
        ".tar.gz", "99de725c8905c7ef13f456aebded4381023fe8a7e24645382f4e790c100bce4c"),
    "macos-arm64": (
        ".tar.gz", "c8544e765781f4152166d8ba64582994e1e16701af603923117aa9518b2f4131"),
    "windows-x86-64": (
        ".zip", "29ba4cf91e67df65712440dd290478e7275874f3e01ac3bcc46462f79d98901b"),
}
HOSTS = {
    ("Linux", "x86_64"): "linux-x86-64",
    ("Darwin", "x86_64"): "macos-x86-64",
    ("Darwin", "arm64"): "macos-arm64",
    ("Windows", "AMD64"): "windows-x86-64",
}
CHECK = "previous-release"


class ArchiveError(Exception):
    """An archive that does not have its pinned SHA-256, or that lacks a program."""


class Unreachable(Exception):
    """A release asset that cannot be downloaded."""


def archive_name(platform):
    """Return the name of the archive of one platform in the release."""
    return f"accipiter-{PREVIOUS_VERSION}-{platform}{ARCHIVES[platform][0]}"


def current_platform():
    """Return the platform of this machine, or None if it is not one of TEC-1.5."""
    return HOSTS.get((host.system(), host.machine()))


def program_names(platform):
    """Return the file names of the programs of one platform."""
    suffix = ".exe" if platform.startswith("windows") else ""
    return [f"{program}{suffix}" for program in PROGRAMS]


def verify(name, data, digest):
    """Raise `ArchiveError` unless `data` has the SHA-256 `digest`."""
    if hashlib.sha256(data).hexdigest() != digest:
        raise ArchiveError(f"TST-2.14: the SHA-256 of {name} is not the pinned one")


def read_member(data, archive, member):
    """Return the bytes of the file `member` of the archive `data`, named `archive`."""
    try:
        if archive.endswith(".zip"):
            with zipfile.ZipFile(io.BytesIO(data)) as opened:
                return opened.read(member)
        with tarfile.open(fileobj=io.BytesIO(data)) as opened:
            return opened.extractfile(member).read()
    except KeyError:
        raise ArchiveError(f"TST-2.14: {archive} lacks {member}") from None


def download(name):
    """Return the bytes of the release asset `name` of the previous version."""
    url = f"{RELEASES}/{PREVIOUS_TAG}/{name}"

    def once():
        with urllib.request.urlopen(url, timeout=TIMEOUT_SECONDS) as response:
            return response.read()

    try:
        return attempts.attempt(once)
    except urllib.error.HTTPError as error:
        raise Unreachable(f"{PREVIOUS_TAG} {name} returned {error.code}") from None
    except (urllib.error.URLError, TimeoutError, OSError) as error:
        raise Unreachable(f"{PREVIOUS_TAG} {name} failed: {type(error).__name__}") from None


def destination(root):
    """Return the directory the binaries of the previous version are written to."""
    return root / "target" / "previous-release" / PREVIOUS_VERSION / "bin"


def fetch(root, platform, fetch_asset):
    """Download, check and unpack the programs of `platform`; return their directory."""
    name = archive_name(platform)
    data = fetch_asset(name)
    verify(name, data, ARCHIVES[platform][1])
    programs = {program: read_member(data, name, program) for program in program_names(platform)}
    directory = destination(root)
    directory.mkdir(parents=True, exist_ok=True)
    for program, content in programs.items():
        path = directory / program
        path.write_bytes(content)
        path.chmod(0o755)
    return directory


def main(arguments, fetch_asset=download):
    """Entry point: return 1 on a wrong archive, or on an unreachable release in CI."""
    root = workspace.root_from_arguments(arguments)
    platform = current_platform()
    try:
        if platform is None:
            raise Unreachable("this machine is not a platform of TEC-1.5")
        fetch(root, platform, fetch_asset)
    except ArchiveError as error:
        print(f"FAIL {CHECK}\n{error}")
        return 1
    except Unreachable as error:
        if os.environ.get("CI"):
            print(f"FAIL {CHECK}\n{error}")
            return 1
        print(f"skip {CHECK} ({error})")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
