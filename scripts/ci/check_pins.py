"""Check `pins`: where each pinned SHA-256 comes from (CIN-1.14).

The programs and files of another release that the build or CI opens are compared with a SHA-256
of this repository first. This check proves where that value came from:

- a pin of a publisher that signs its list of sums must be in that list, whose signature
  `release_sums.py` verifies: `scripts/ci/fetch_previous_release.py` and
  `scripts/release/delivery_check.py`;
- a pin of a publisher that signs no list must be one of `EXCEPTIONS`, a closed list by name, come
  from the address written there, and have beside it a comment with its source and its day,
  `taken from <address> on <YYYY-MM-DD>`: `crates/accipiter-executor-duckdb/extensions.pins`;
- a SHA-256 in any other program, task or list of pins fails: it has neither.

A container image is named by its digest, `sha256:<digest>`, which is its address and not a value
to compare with, and the packages of a registry have their lock files; neither is a pin here.

Usage: check_pins.py [--written]. With `--written` it checks only what the files say and downloads
nothing.
"""
import datetime
import pathlib
import re
import sys
from typing import NamedTuple

import fetch_previous_release
import release_sums
import workspace

sys.path.append(str(workspace.REPOSITORY_ROOT / "scripts" / "release"))
import delivery_check  # noqa: E402  (its folder is on the path only from here)

EXTENSIONS = "crates/accipiter-executor-duckdb/extensions.pins"
# The files that hold a pin which a signed list proves.
SIGNED_FILES = ("scripts/ci/fetch_previous_release.py", "scripts/release/delivery_check.py")
# What has no signed list, by the name of its pin, with the only address it may come from. A
# publisher that signs its list never enters here.
EXCEPTIONS = {
    "ducklake": "https://extensions.duckdb.org/",
    "sqlite_scanner": "https://extensions.duckdb.org/",
}
# Where a pin can be: the programs, the tasks and the lists of pins.
PLACES = ("justfile", "scripts/**/*.py", "scripts/**/*.sh", ".github/workflows/*.yml",
          "crates/**/*.pins", "crates/*/build.rs", "delivery/*.toml")
TESTS = "scripts/ci/tests/"
DIGEST = re.compile(r"(?<![0-9a-f:])[0-9a-f]{64}(?![0-9a-f])")
TAKEN = re.compile(r"taken from (?P<address>https://\S+) on (?P<day>\d{4}-\d{2}-\d{2})\b")
CHECK = "pins"


class Pin(NamedTuple):
    """A pinned value whose publisher signs its list of sums."""

    where: str
    publisher: str
    version: str
    file: str
    digest: str


def signed_pins():
    """Return the pins that a signed list must hold, as the programs that use them read them."""
    previous = fetch_previous_release
    pins = [
        Pin(SIGNED_FILES[0], "accipiter", previous.PREVIOUS_VERSION,
            previous.archive_name(platform), digest)
        for platform, (_, digest) in previous.ARCHIVES.items()
    ]
    archive = delivery_check.ADDRESS.rsplit("/", 1)[-1]
    pins.append(Pin(SIGNED_FILES[1], "ornis", delivery_check.VERSION, archive,
                    delivery_check.SHA256))
    return pins


def unproved(pins, sums_of):
    """Return one message per pin that the signed list of its release does not hold."""
    lists, messages = {}, []
    for pin in pins:
        release = (pin.publisher, pin.version)
        if release not in lists:
            try:
                lists[release] = sums_of(*release)
            except release_sums.SumsError as error:
                messages.append(f"{pin.where}: {error}")
                lists[release] = None
        sums = lists[release]
        if sums is not None and sums.get(pin.file) != pin.digest:
            messages.append(f"{pin.where}: CIN-1.14: the pin of {pin.file} is not the one of the "
                            f"signed list of {pin.publisher} {pin.version}")
    return messages


def is_day(text):
    """Return whether `text` is a day of the calendar."""
    try:
        datetime.date.fromisoformat(text)
    except ValueError:
        return False
    return True


def note_of(comment):
    """Return the address of the note of `comment`, its source and its day, or None."""
    match = TAKEN.search(" ".join(comment))
    return match.group("address") if match and is_day(match.group("day")) else None


def exception_problem(entry, note):
    """Return why the pin `entry` of the list of exceptions has no known origin, or None. `note` is
    the address that the comment above it says."""
    name, *_, address = entry.split()
    allowed = EXCEPTIONS.get(name)
    if allowed is None or not address.startswith(allowed):
        return f"{name} from {address} has no signed list and is not one of the exceptions"
    if note is None:
        return f"nothing beside the pin of {name} says where it was taken from and on what day"
    if not address.startswith(note):
        return f"{name} comes from {address}, and its note says {note}"
    return None


def exceptions_without_origin(text):
    """Return one message per pin of the list `text` without a known origin. A comment is that of
    the pins that follow it, until another comment."""
    messages, comment, entries_seen = [], [], False
    for number, line in enumerate(text.splitlines(), start=1):
        if line.startswith("#"):
            comment = [line[1:].strip()] if entries_seen else [*comment, line[1:].strip()]
            entries_seen = False
        elif line.strip():
            entries_seen = True
            problem = exception_problem(line, note_of(comment))
            if problem:
                messages.append(f"{EXTENSIONS}:{number}: CIN-1.14: {problem}")
    return messages


def pins_elsewhere(root):
    """Return one message per SHA-256 in a file that this check does not know."""
    messages = []
    for path in sorted({path for place in PLACES for path in root.glob(place)}):
        name = path.relative_to(root).as_posix()
        if name.startswith(TESTS) or name in (*SIGNED_FILES, EXTENSIONS):
            continue
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), start=1):
            if DIGEST.search(line):
                messages.append(f"{name}:{number}: CIN-1.14: a pin with neither a signed list nor "
                                "an exception")
    return messages


def written_problems(root):
    """Return what is wrong with what the files of `root` say of their pins."""
    text = (root / EXTENSIONS).read_text(encoding="utf-8")
    return exceptions_without_origin(text) + pins_elsewhere(root)


def main(arguments, sums_of=release_sums.verified_sums):
    """Entry point: print the problems and return 1 if there is any."""
    if arguments not in ([], ["--written"]):
        print("usage: check_pins.py [--written]", file=sys.stderr)
        return 2
    problems = written_problems(pathlib.Path(workspace.REPOSITORY_ROOT))
    if not arguments:
        problems = unproved(signed_pins(), sums_of) + problems
    print("\n".join([f"FAIL {CHECK}", *problems]) if problems else f"ok {CHECK}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
