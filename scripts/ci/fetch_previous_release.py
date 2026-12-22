"""Fetch the release binaries of the previous version for the coexistence test (TST-2.14).

The test of ADM-8.3 runs a replica of the previous version beside one built from the branch. This
script downloads the two binaries of that version for this platform (`accipiter` and
`accipiter-worker`, published alone until 0.5) and the release's `SHA256SUMS`
from this repository's GitHub release. It checks the SHA-256 of each binary against
`SHA256SUMS` before anything can run it, then writes both, executable, side by side into the
ignored directory `target/previous-release/<version>/bin/`, as a release installs them (OPS-1.1).
Nothing is built from source and nothing is committed.

A binary whose SHA-256 differs from `SHA256SUMS`, or that `SHA256SUMS` does not list, fails.
An unreachable release prints one `skip` line and exits 0, or fails when `CI` is set.

Usage: fetch_previous_release.py [--root <repository>]
"""
import hashlib
import os
import platform as host
import re
import sys
import urllib.error
import urllib.request

import attempts
import workspace

# The version the coexistence test runs beside the branch, and its tag (ADM-8.3): 0.3.1, the
# release that shipped the 0.3 line, since the release of v0.3.0 has no assets.
PREVIOUS_VERSION = "0.3.1"
PREVIOUS_TAG = f"v{PREVIOUS_VERSION}"
# This repository's releases; the release assets are public.
RELEASES = "https://github.com/eribertocz/accipiter/releases/download"
TIMEOUT_SECONDS = 120
# The files of that release: two programs for each platform of TEC-1.5, whose name ends with the
# suffix given here, and the file of their sums.
BINARIES = ("accipiter", "accipiter-worker")
PLATFORMS = {
    "linux-x86-64": "",
    "macos-x86-64": "",
    "macos-arm64": "",
    "windows-x86-64": ".exe",
}
HOSTS = {
    ("Linux", "x86_64"): "linux-x86-64",
    ("Darwin", "x86_64"): "macos-x86-64",
    ("Darwin", "arm64"): "macos-arm64",
    ("Windows", "AMD64"): "windows-x86-64",
}
CHECKSUMS = "SHA256SUMS"
CHECK = "previous-release"
# One line of `sha256sum`: the digest, a space, a space or `*`, and the file name.
CHECKSUM_LINE = re.compile(r"^(?P<digest>[0-9A-Fa-f]{64}) [ *](?P<name>.+)$")


class ChecksumError(Exception):
    """A binary whose SHA-256 does not match the release's `SHA256SUMS`."""


class Unreachable(Exception):
    """A release asset that cannot be downloaded."""


def binary_name(binary, version, platform):
    """Return the release name of one binary."""
    return f"{binary}-{version}-{platform}{PLATFORMS[platform]}"


def current_platform():
    """Return the platform of this machine, or None if it is not one of TEC-1.5."""
    return HOSTS.get((host.system(), host.machine()))


def parse_checksums(text):
    """Return the `{name: digest}` of a `SHA256SUMS` text in the format of `sha256sum`."""
    checksums = {}
    for line in text.splitlines():
        found = CHECKSUM_LINE.match(line)
        if found:
            checksums[found.group("name")] = found.group("digest").lower()
    return checksums


def verify(checksums, name, data):
    """Raise `ChecksumError` unless `data` has the SHA-256 that `checksums` lists for `name`."""
    expected = checksums.get(name)
    if expected is None:
        raise ChecksumError(f"TST-2.14: {name} is not listed in {CHECKSUMS}")
    if hashlib.sha256(data).hexdigest() != expected:
        raise ChecksumError(
            f"TST-2.14: the SHA-256 of {name} does not match {CHECKSUMS}"
        )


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
    """Download, check and install the binaries of `platform`; return their directory."""
    checksums = parse_checksums(fetch_asset(CHECKSUMS).decode("utf-8"))
    suffix = PLATFORMS[platform]
    binaries = {}
    for binary in BINARIES:
        name = binary_name(binary, PREVIOUS_VERSION, platform)
        data = fetch_asset(name)
        verify(checksums, name, data)
        binaries[f"{binary}{suffix}"] = data
    directory = destination(root)
    directory.mkdir(parents=True, exist_ok=True)
    for name, data in binaries.items():
        path = directory / name
        path.write_bytes(data)
        path.chmod(0o755)
    return directory


def main(arguments, fetch_asset=download):
    """Entry point: return 1 on a checksum failure, or on an unreachable release in CI."""
    root = workspace.root_from_arguments(arguments)
    platform = current_platform()
    try:
        if platform is None:
            raise Unreachable("this machine is not a platform of TEC-1.5")
        fetch(root, platform, fetch_asset)
    except ChecksumError as error:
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
