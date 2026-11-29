"""Assemble and check the assets of a release (CIN-4.3 steps 2, 3 and 5, CIN-4.4, API-8.3).

Usage:
    release_assets.py stage --platform <platform> --version <version> --output <directory>
    release_assets.py list --assets <directory> --version <version> [--platforms <p,...>]
    release_assets.py platform
    release_assets.py version

`stage` copies the two binaries built by `cargo build --release` and their bills of materials
written by `cargo cyclonedx --describe binaries` into the output directory, under their release
names. `list` checks that the assets directory holds every binary, bill of materials and the
traceability table (and, from 0.3.0, the compatibility matrix), writes `SHA256SUMS` of the
binaries, and prints the full asset list, one path per line: those files, every contract schema
of `spec/contracts/schemas/` and `spec/doors/api/openapi.yaml`. A missing asset fails, so the
release is not created and nothing is attached. `platform` prints the platform of this machine,
and `version` the workspace version of `Cargo.toml`.
"""
import hashlib
import pathlib
import platform as host
import shutil
import sys

import build_compatibility_matrix
import workspace

# Each binary of a release and the crate directory that builds it.
BINARIES = {"accipiter": "accipiter-program", "accipiter-worker": "accipiter-worker"}
# The four platforms of TEC-1.5 and the suffix of their executables.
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
TRACEABILITY = "traceability.md"
SCHEMAS = pathlib.Path("spec") / "contracts" / "schemas"
OPENAPI = pathlib.Path("spec") / "doors" / "api" / "openapi.yaml"
MATRIX = (build_compatibility_matrix.JSON_NAME, build_compatibility_matrix.MARKDOWN_NAME)
USAGE = __doc__.split("\n\n", 2)[1]


class AssetError(Exception):
    """An asset of the release that is missing or unknown."""


def binary_name(binary, version, platform):
    """Return the release name of one binary."""
    return f"{binary}-{version}-{platform}{PLATFORMS[platform]}"


def bill_of_materials_name(binary, version, platform):
    """Return the release name of the bill of materials of one binary (CycloneDX JSON)."""
    return f"{binary}-{version}-{platform}.cdx.json"


def stage(root, platform, version, output):
    """Copy the binaries and the bills of materials of one platform under their release names."""
    if platform not in PLATFORMS:
        raise AssetError(f"CIN-4.3: unknown platform {platform}")
    output.mkdir(parents=True, exist_ok=True)
    staged = []
    for binary, crate in BINARIES.items():
        sources = (
            (root / "target" / "release" / f"{binary}{PLATFORMS[platform]}",
             binary_name(binary, version, platform)),
            (root / "crates" / crate / f"{binary}_bin.cdx.json",
             bill_of_materials_name(binary, version, platform)),
        )
        for source, name in sources:
            if not source.is_file():
                raise AssetError(f"CIN-4.3: {source.relative_to(root)} was not built")
            shutil.copyfile(source, output / name)
            staged.append(output / name)
    return staged


def built_names(version, platforms):
    """Return the names of the binaries and of the bills of materials, sorted."""
    binaries = sorted(binary_name(b, version, p) for b in BINARIES for p in platforms)
    boms = sorted(bill_of_materials_name(b, version, p) for b in BINARIES for p in platforms)
    return binaries, boms


def checksums(directory, names):
    """Return the `SHA256SUMS` text of the named files, in the format of `sha256sum`."""
    lines = []
    for name in names:
        digest = hashlib.sha256((directory / name).read_bytes()).hexdigest()
        lines.append(f"{digest}  {name}")
    return "\n".join(lines) + "\n"


def specification_assets(root):
    """Return every contract schema (API-8.3) and the OpenAPI description, sorted."""
    schemas = sorted(path for path in (root / SCHEMAS).iterdir() if path.is_file())
    return [*schemas, root / OPENAPI]


def assets(root, directory, version, platforms):
    """Check the assets directory, write `SHA256SUMS` and return every asset of the release."""
    binaries, boms = built_names(version, platforms)
    generated = [TRACEABILITY]
    if build_compatibility_matrix.matrix_required(version):
        generated.extend(MATRIX)
    missing = [name for name in [*binaries, *boms, *generated] if not (directory / name).is_file()]
    if missing:
        raise AssetError(f"CIN-4.4: missing assets: {', '.join(missing)}")
    (directory / CHECKSUMS).write_text(checksums(directory, binaries), encoding="utf-8")
    built = [directory / name for name in [*binaries, CHECKSUMS, *boms, *generated]]
    return built + specification_assets(root)


def current_platform():
    """Return the platform of this machine, or None if it is not one of TEC-1.5."""
    return HOSTS.get((host.system(), host.machine()))


def options(arguments, names):
    """Return the `--name value` pairs of the arguments, or None if they are not exactly those."""
    pairs = dict(zip(arguments[0::2], arguments[1::2]))
    if len(arguments) % 2 or not set(names[0]) <= set(pairs) <= set(names[0] + names[1]):
        return None
    return {key[2:]: value for key, value in pairs.items()}


def run(command, arguments, root):
    """Run one command; return the lines to print. Raise `AssetError` on a missing asset."""
    if command == "platform" and not arguments:
        return [current_platform() or "unknown"]
    if command == "version" and not arguments:
        manifest = workspace.read_toml(root / "Cargo.toml")
        return [manifest["workspace"]["package"]["version"]]
    if command == "stage":
        given = options(arguments, (["--platform", "--version", "--output"], []))
        if given is not None:
            output = pathlib.Path(given["output"])
            stage(root, given["platform"], given["version"], output)
            return []
    if command == "list":
        given = options(arguments, (["--assets", "--version"], ["--platforms"]))
        if given is not None:
            platforms = given.get("platforms", ",".join(PLATFORMS)).split(",")
            unknown = [name for name in platforms if name not in PLATFORMS]
            if unknown:
                raise AssetError(f"CIN-4.3: unknown platform {', '.join(unknown)}")
            listed = assets(root, pathlib.Path(given["assets"]), given["version"], platforms)
            return [str(path) for path in listed]
    return None


def main(arguments, root=workspace.REPOSITORY_ROOT):
    """Entry point: print the result of the command; return 1 if an asset is missing."""
    if not arguments:
        print(USAGE, file=sys.stderr)
        return 2
    try:
        lines = run(arguments[0], arguments[1:], root)
    except AssetError as error:
        print(f"FAIL release-assets\n{error}")
        return 1
    if lines is None:
        print(USAGE, file=sys.stderr)
        return 2
    if lines:
        print("\n".join(lines))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
