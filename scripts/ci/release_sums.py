"""Take the SHA-256 of the files of a release from the list its publisher signed (CIN-1.14).

A release of this repository or of `ornis` publishes `<name>-<version>-sha256sums.txt` with its
Sigstore bundle. This program downloads both and has `gh attestation verify` check the bundle
against the repository of the publisher, its release workflow and the tag of the version. Only then
does it read the list. A list that another repository, another workflow or another tag signed, and
a list that changed after it was signed, give no sum.

Usage: release_sums.py <name> <version>. It prints the list, or one `FAIL` line with the reason.
`gh` takes the token of `GH_TOKEN`, which needs no permission: the releases are public.
"""
import pathlib
import re
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request

import attempts

# The publishers that sign the list of sums of their releases, each with its repository.
PUBLISHERS = {
    "accipiter": "eribertocz/accipiter",
    "ornis": "eribertocz/ornis",
}
RELEASE_WORKFLOW = ".github/workflows/release.yml"
BUNDLE_SUFFIX = ".sigstore.json"
TIMEOUT_SECONDS = 60
VERSION = re.compile(r"^\d+\.\d+\.\d+$")
LINE = re.compile(r"^(?P<digest>[0-9a-f]{64}) [ *](?P<file>\S+)$")
CHECK = "release-sums"


class SumsError(Exception):
    """A list of sums that cannot be read or that its publisher did not sign."""


def list_name(name, version):
    """Return the name of the list of sums of a release."""
    return f"{name}-{version}-sha256sums.txt"


def download(url):
    """Return the bytes of `url`."""

    def once():
        with urllib.request.urlopen(url, timeout=TIMEOUT_SECONDS) as response:
            return response.read()

    try:
        return attempts.attempt(once)
    except (urllib.error.URLError, OSError) as error:
        reason = getattr(error, "code", type(error).__name__)
        raise SumsError(f"CIN-1.14: {url} cannot be read ({reason})") from None


def verification(path, repository, version):
    """Return the command that verifies the bundle beside `path`: who signed it, with which
    workflow, and at which tag."""
    return [
        "gh", "attestation", "verify", str(path),
        "--bundle", f"{path}{BUNDLE_SUFFIX}",
        "--repo", repository,
        "--signer-workflow", f"{repository}/{RELEASE_WORKFLOW}",
        "--source-ref", f"refs/tags/v{version}",
        "--deny-self-hosted-runners",
    ]


def run(command):
    """Run `command`; return its status and what it wrote."""
    try:
        completed = subprocess.run(command, capture_output=True, text=True, check=False)
    except FileNotFoundError:
        raise SumsError(f"CIN-1.14: {command[0]} is not installed") from None
    return completed.returncode, completed.stdout + completed.stderr


def parse(text, name):
    """Return the sum of each file of the list `text`, named `name`."""
    sums = {}
    for line in text.splitlines():
        match = LINE.match(line)
        if match is None or match.group("file") in sums:
            raise SumsError(f"CIN-1.14: {name} is not a list of sums")
        sums[match.group("file")] = match.group("digest")
    if not sums:
        raise SumsError(f"CIN-1.14: {name} is empty")
    return sums


def verified_sums(name, version, read=download, execute=run):
    """Return the sum of each file of the release `version` of the publisher `name`, once the
    signature of its list is verified."""
    repository = PUBLISHERS.get(name)
    if repository is None or not VERSION.match(version):
        raise SumsError(f"CIN-1.14: {name} {version} is not a release with a signed list")
    listed = list_name(name, version)
    address = f"https://github.com/{repository}/releases/download/v{version}/{listed}"
    content = read(address)
    with tempfile.TemporaryDirectory() as directory:
        path = pathlib.Path(directory) / listed
        path.write_bytes(content)
        pathlib.Path(f"{path}{BUNDLE_SUFFIX}").write_bytes(read(address + BUNDLE_SUFFIX))
        status, output = execute(verification(path, repository, version))
    if status != 0:
        raise SumsError(
            f"CIN-1.14: the release workflow of {repository} did not sign {listed}\n"
            + output.strip())
    return parse(content.decode("utf-8", errors="replace"), listed)


def main(arguments):
    """Entry point."""
    if len(arguments) != 2:
        print("usage: release_sums.py <name> <version>", file=sys.stderr)
        return 2
    try:
        sums = verified_sums(*arguments)
    except SumsError as error:
        print(f"FAIL {CHECK}\n{error}")
        return 1
    for file, digest in sums.items():
        print(f"{digest}  {file}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
