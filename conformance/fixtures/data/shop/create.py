"""Create the data set `shop` in the directory given (CFS-2).

It is the publication that the `mergus` program wrote for an invented shop (TST-3.5a), which
`crates/accipiter-program/tests/mergus_publication` keeps with its `README.md`. This program copies
its gold zone, replaces the folder it was published in by the folder of the copy, in the JSON
documents and in the metadata of DuckLake, and leaves the pointer at the second of its three
publications, so that a case can publish the third one. It writes no manifest.

Its publications, each with the tables whose data it changed:

- `0dafccfdf887ecf5cb44fcc17f5523f6`: all four tables, with 24 orders;
- `6197b955e821b91b09efa62a94a99dc3`: `orders`, with 30, and `customers`;
- `46d88acdc6e0aa73ac38bf911f934ab0`: `orders`.

They can be read until 2027-01-01T18:07Z, so the clock of a case is before it.

Usage: create.py <directory>.
"""
import json
import pathlib
import shutil
import sqlite3
import sys

REPOSITORY = pathlib.Path(__file__).resolve().parents[4]
GOLD = REPOSITORY / "crates/accipiter-program/tests/mergus_publication/gold"
# The folder the project was published in, as its README states.
PUBLISHED_IN = "/srv/shop/gold"
FIRST_OFFERED = "6197b955e821b91b09efa62a94a99dc3"


def moved(value, folder):
    """Return `value` with `PUBLISHED_IN` replaced by `folder` in every text."""
    if isinstance(value, str):
        return value.replace(PUBLISHED_IN, folder)
    if isinstance(value, list):
        return [moved(item, folder) for item in value]
    if isinstance(value, dict):
        return {name: moved(member, folder) for name, member in value.items()}
    return value


def create(destination):
    """Write the data set to `destination`."""
    folder = destination.resolve().as_posix()
    shutil.copytree(GOLD, destination, dirs_exist_ok=True)
    for path in sorted((destination / "catalog").rglob("*.json")):
        document = json.loads(path.read_text(encoding="utf-8"))
        path.write_text(json.dumps(moved(document, folder)), encoding="utf-8")
    metadata = sqlite3.connect(destination / "catalog.sqlite")
    with metadata:
        metadata.execute(
            "UPDATE ducklake_metadata SET value = replace(value, ?, ?) WHERE key = 'data_path'",
            (PUBLISHED_IN, folder),
        )
    metadata.close()
    manifest = json.loads(
        (destination / f"catalog/manifests/{FIRST_OFFERED}.json").read_text(encoding="utf-8")
    )
    pointer = {"manifest_id": FIRST_OFFERED, "moved_at": manifest["published_at"]}
    latest = destination / "catalog/envs/prod/latest"
    latest.write_text(json.dumps(pointer), encoding="utf-8")


def main(arguments):
    """Entry point."""
    if len(arguments) != 1:
        print("usage: create.py <directory>", file=sys.stderr)
        return 2
    create(pathlib.Path(arguments[0]))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
