"""Assemble the delivery files of a release, without signing them (CIN-4.3 step 3, CIN-4.8).

Usage: assemble.py --builds <directory> --output <directory> [--attached <directory>]

`<builds>/<platform>/` holds the two programs that `build.py` wrote for each platform. The
output directory receives, for each platform, the archive and its bill of materials; the image;
every contract schema and `openapi.yaml`; the files of `--attached` (the traceability table and
the compatibility matrix); the release sheet; and the checksums of them all.

The version is that of `Cargo.toml` and the commit is `HEAD`. The release workflow and the dry
run call this same script, so both make the same files.
"""
import argparse
import pathlib
import shutil
import sys

import archive
import components
import documents
import image
import libraries
import platforms
import sheet
from commands import ROOT, ReleaseError, output_of, workspace_version

OPENAPI = ROOT / "spec" / "doors" / "api" / "openapi.yaml"


def read_programs(directory, platform):
    """Return the bytes of the programs of a platform, by file name, after checking them."""
    paths = [directory / platform.identifier / (program + platform.program_suffix)
             for program in documents.PROGRAMS]
    missing = [path.name for path in paths if not path.is_file()]
    if missing:
        raise ReleaseError(f"CIN-4.4: {platform.identifier} lacks {', '.join(missing)}")
    libraries.check(platform, paths)
    return {path.name: path.read_bytes() for path in paths}


def write_platform(platform, version, modified, builds, output):
    """Write the archive and the bill of a platform; return its programs and its `NOTICES`."""
    programs = read_programs(builds, platform)
    found = components.components(platform)
    notices = documents.notices(version, found).encode("utf-8")
    start = sheet.stem(version, platform)
    (output / f"{start}.cdx.json").write_text(documents.bill(version, found), encoding="utf-8")
    license_text = (ROOT / "LICENSE").read_bytes()
    content = archive.archive(platform, programs, license_text, notices, modified)
    (output / (start + platform.archive_suffix)).write_bytes(content)
    return programs, notices


def write_image(version, commit, modified, programs, notices, output):
    """Write the image layout archive and return the digest of the image."""
    layers = image.base_layers()
    layers.append(image.program_layer(programs, (ROOT / "LICENSE").read_bytes(), notices,
                                      modified))
    content, digest = image.image(version, commit, modified, layers)
    (output / sheet.image_name(version)).write_bytes(content)
    return digest


def copy_attached(directory, output):
    """Copy the contracts and the files of the directory; return their names."""
    paths = [*sorted(sheet.CONTRACTS.iterdir()), OPENAPI]
    if directory is not None:
        paths += sorted(path for path in directory.iterdir() if path.is_file())
    for path in paths:
        shutil.copyfile(path, output / path.name)
    return [path.name for path in paths]


def assemble(builds, output, attached=None):
    """Write every file of the release into the output directory, which must be empty."""
    output.mkdir(parents=True, exist_ok=True)
    if any(output.iterdir()):
        raise ReleaseError(f"CIN-4.8: {output} is not empty")
    version = workspace_version()
    commit = output_of(["git", "rev-parse", "HEAD"]).strip()
    modified = int(output_of(["git", "show", "--no-patch", "--format=%ct", "HEAD"]))
    held = {platform: write_platform(platform, version, modified, builds, output)
            for platform in platforms.PLATFORMS}
    programs, notices = held[platforms.IMAGE_PLATFORM]
    digest = write_image(version, commit, modified, programs, notices, output)
    sheet.write(output, version, commit, digest, copy_attached(attached, output))


def main(arguments):
    """Entry point."""
    parser = argparse.ArgumentParser(description="Assemble the delivery files of a release.")
    parser.add_argument("--builds", type=pathlib.Path, required=True)
    parser.add_argument("--output", type=pathlib.Path, required=True)
    parser.add_argument("--attached", type=pathlib.Path)
    given = parser.parse_args(arguments)
    try:
        assemble(given.builds, given.output, given.attached)
    except ReleaseError as error:
        print(f"FAIL assemble\n{error}")
        return 1
    print("ok assemble")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
