"""Check `manifest-provenance`: the test manifests are copies of published ones (CFS-2.2, TST-3.5).

Every file under `conformance/fixtures/manifests/`, other than `provenance.toml` itself, MUST have
an entry in `conformance/fixtures/manifests/provenance.toml` that gives the published Mergus
release it was copied from and the SHA-256 of the file:

    [[manifest]]
    file = "readings-v1.yaml"      # path under conformance/fixtures/manifests/, with "/"
    mergus_release = "0.4.0"
    sha256 = "<64 lower-case hexadecimal digits>"

The check fails on a file without an entry, on an entry whose hash differs from the file, and on
an entry that is malformed or names no file (conformance-suite.md case 5).
"""
import hashlib
import re
import sys
import tomllib

import workspace

MANIFESTS = ("conformance", "fixtures", "manifests")
PROVENANCE = "provenance.toml"
RELEASE = re.compile(r"^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$")
SHA256 = re.compile(r"^[0-9a-f]{64}$")


def manifest_files(directory):
    """Return the manifest files under `directory`, as paths written with "/", sorted."""
    if not directory.is_dir():
        return []
    return sorted(
        path.relative_to(directory).as_posix()
        for path in directory.rglob("*")
        if path.is_file() and path.relative_to(directory).as_posix() != PROVENANCE
    )


def read_entries(directory):
    """Return the entries of `provenance.toml`, or a message if it cannot be read."""
    path = directory / PROVENANCE
    if not path.is_file():
        return [], None
    try:
        with open(path, "rb") as file:
            entries = tomllib.load(file).get("manifest", [])
    except tomllib.TOMLDecodeError as error:
        return [], f"CFS-2.2: {PROVENANCE} is not TOML: {error}"
    if not isinstance(entries, list) or not all(isinstance(entry, dict) for entry in entries):
        return [], f"CFS-2.2: {PROVENANCE}: `manifest` is not a list of tables"
    return entries, None


def entry_violations(directory, entry, files):
    """Return the messages for one entry of `provenance.toml`."""
    name = entry.get("file")
    if not isinstance(name, str) or name not in files:
        return [f"CFS-2.2: {PROVENANCE}: entry {name!r} names no manifest file"]
    messages = []
    release = entry.get("mergus_release")
    if not isinstance(release, str) or not RELEASE.match(release):
        messages.append(f"CFS-2.2: {name}: mergus_release is not a published release x.y.z")
    expected = entry.get("sha256")
    if not isinstance(expected, str) or not SHA256.match(expected):
        messages.append(f"CFS-2.2: {name}: sha256 is not 64 lower-case hexadecimal digits")
    elif hashlib.sha256((directory / name).read_bytes()).hexdigest() != expected:
        messages.append(f"CFS-2.2: {name}: SHA-256 differs from provenance.toml")
    return messages


def violations(root):
    """Return one message per manifest without a correct provenance entry."""
    directory = root.joinpath(*MANIFESTS)
    files = manifest_files(directory)
    entries, error = read_entries(directory)
    if error:
        return [error]
    messages, described = [], set()
    for entry in entries:
        messages.extend(entry_violations(directory, entry, files))
        name = entry.get("file")
        if name in described:
            messages.append(f"CFS-2.2: {PROVENANCE}: {name} has more than one entry")
        described.add(name)
    for name in files:
        if name not in described:
            messages.append(f"CFS-2.2: {name} has no entry in {PROVENANCE}")
    return messages


def main(arguments):
    """Entry point: print the violations and return 1 if there is any."""
    messages = violations(workspace.root_from_arguments(arguments))
    if messages:
        print("\n".join(messages))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
