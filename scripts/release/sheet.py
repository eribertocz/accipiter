"""The release sheet and the checksums file of a release (CIN-4.8 item 3).

Usage:
    sheet.py signed <version>        prints, as a JSON list, every file that has its own signature
    sheet.py image-digest <sheet>    prints the digest of the image that a sheet states

What the sheet says of the version is in `delivery/release-sheet.toml`; what is computed here is
the version, its commit, its files and the contracts it publishes. The sheet is checked against
the schema of `ornis` (`delivery/release-sheet-1.schema.json`).
"""
import hashlib
import json
import pathlib
import sys
import tomllib

import platforms
from commands import ROOT, ReleaseError
from image import PROGRAM_PATH, REPOSITORY, USER

FACTS = ROOT / "delivery" / "release-sheet.toml"
SCHEMA = ROOT / "delivery" / "release-sheet-1.schema.json"
CONTRACTS = ROOT / "spec" / "contracts" / "schemas"
BUNDLE_SUFFIX = ".sigstore.json"
WORKFLOW = ".github/workflows/release.yml"
REFERENCE = "spec/reference/configuration.md"


def sha256_of(path):
    """Return the hexadecimal SHA-256 of a file."""
    with open(path, "rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def by_bytes(names):
    """Return names sorted by the bytes of their UTF-8 text, the order of `DLV-4.1`."""
    return sorted(names, key=lambda name: name.encode("utf-8"))


def stem(version, platform):
    """Return the start of the names of the files of a platform."""
    return f"accipiter-{version}-{platform.identifier}"


def image_name(version):
    """Return the name of the image layout archive."""
    return f"{stem(version, platforms.IMAGE_PLATFORM)}.oci.tar"


def sheet_name(version):
    """Return the name of the release sheet."""
    return f"accipiter-{version}-release.json"


def checksums_name(version):
    """Return the name of the checksums file."""
    return f"accipiter-{version}-sha256sums.txt"


def listed_files(version):
    """Return the role and the platform of every file of the sheet, by its name."""
    found = {image_name(version): ("image", platforms.IMAGE_PLATFORM.identifier)}
    for platform in platforms.PLATFORMS:
        start = stem(version, platform)
        found[start + platform.archive_suffix] = ("archive", platform.identifier)
        found[start + ".cdx.json"] = ("bill_of_materials", platform.identifier)
    return found


def signed_files(version):
    """Return every file of the delivery, each with a signature of its own (`DLV-4.2`)."""
    return by_bytes([*listed_files(version), sheet_name(version), checksums_name(version)])


def file_entries(directory, version, image_digest):
    """Return the entries of `files`, read from the files of the directory."""
    listed = listed_files(version)
    entries = []
    for name in by_bytes(listed):
        role, platform = listed[name]
        path = directory / name
        entry = {"name": name, "role": role, "platform": platform,
                 "sha256": sha256_of(path), "size": path.stat().st_size}
        if role == "image":
            entry |= {"image_digest": image_digest, "program_path": PROGRAM_PATH,
                      "user": f"{USER}:{USER}"}
        entries.append(entry)
    return entries


def provided_contracts(directory=CONTRACTS):
    """Return the name and the version of every contract that Accipiter publishes."""
    found = []
    for path in sorted(directory.glob("*.schema.json")):
        schema = json.loads(path.read_text(encoding="utf-8"))
        found.append({"name": schema["properties"]["contract"]["const"],
                      "version": schema["$id"].rsplit("/", 1)[1]})
    return found


def sheet(directory, version, commit, image_digest):
    """Return the release sheet of the files of the directory."""
    facts = tomllib.loads(FACTS.read_text(encoding="utf-8"))
    if facts.pop("describes") != version:
        raise ReleaseError(f"CIN-4.8: {FACTS.name} does not describe the version {version}")
    bindings = dict.fromkeys(facts["configuration"].pop("absent_bindings"))
    issuer_keys = dict.fromkeys(facts["configuration"].pop("absent_issuer_keys"))
    bindings |= facts["configuration"].pop("bindings")
    bindings["issuer_keys"] = issuer_keys | bindings["issuer_keys"]
    # TOML has no null: a key removed without another in its place says no `replacement`.
    for change in facts["upgrade"]["configuration_changes"]:
        change.setdefault("replacement", None)
    configuration = {"format": "toml", "schema": None,
                     "reference": f"{REPOSITORY}/blob/v{version}/{REFERENCE}",
                     "bindings": bindings}
    return {
        "delivery_contract": "1.1",
        "module": "accipiter",
        "version": version,
        "kind": "service",
        "source": {"repository": REPOSITORY, "tag": f"v{version}", "commit": commit,
                   "release_workflow": WORKFLOW},
        "platforms": [platform.identifier for platform in platforms.PLATFORMS],
        "files": file_entries(directory, version, image_digest),
        **facts,
        "configuration": configuration,
        "provides": provided_contracts(),
        "advisories": f"{REPOSITORY}/security/advisories",
    }


def check_schema(document):
    """Raise `ReleaseError` when the sheet does not match the schema of `ornis`."""
    # Imported here: the tests of the other functions run without this package.
    import jsonschema

    schema = json.loads(SCHEMA.read_text(encoding="utf-8"))
    found = [f"CIN-4.8: release sheet {error.json_path}: {error.message}"
             for error in jsonschema.Draft202012Validator(schema).iter_errors(document)]
    if found:
        raise ReleaseError("\n".join(found))


def checksums(directory, names):
    """Return the checksums file of the named files, in the format of `sha256sum`."""
    return "".join(f"{sha256_of(directory / name)}  {name}\n" for name in by_bytes(names))


def write(directory, version, commit, image_digest, attached):
    """Write the sheet, then the checksums of every file, the attached ones included."""
    document = sheet(directory, version, commit, image_digest)
    check_schema(document)
    text = json.dumps(document, indent=2, ensure_ascii=False) + "\n"
    (directory / sheet_name(version)).write_text(text, encoding="utf-8")
    names = [*listed_files(version), sheet_name(version), *attached]
    (directory / checksums_name(version)).write_text(checksums(directory, names),
                                                     encoding="utf-8")


def stated_image_digest(path):
    """Return the digest of the image that the sheet at a path states."""
    files = json.loads(pathlib.Path(path).read_text(encoding="utf-8"))["files"]
    return next(entry["image_digest"] for entry in files if entry["role"] == "image")


def main(arguments):
    """Entry point."""
    if len(arguments) == 2 and arguments[0] == "signed":
        print(json.dumps(signed_files(arguments[1])))
    elif len(arguments) == 2 and arguments[0] == "image-digest":
        print(stated_image_digest(arguments[1]))
    else:
        print(__doc__.split("\n\n")[1], file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
