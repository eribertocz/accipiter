"""Publish a release: its files on GitHub and its image in the registry (CIN-4.3 step 5, CIN-4.4,
CIN-4.5, CIN-4.7).

Usage:
    publish_release.py --tag <tag> --assets <file> --guide <url> --image <archive>
                       --reference <registry>/<repository>:<version> --digest <digest>

The assets file holds one path per line, as `scripts/release/assets.py` prints them. The maintainer
normally creates the release from the web, with the tag and the notes (CIN-4.1, CIN-4.2): then
every asset is attached to it in one upload, its title and notes are kept, and one last line
linking the verification guide is appended to the notes once (CIN-4.5). If the upload fails,
every asset this run attached is deleted, so the release stays without artifacts (CIN-4.4).
If no release exists (a tag pushed with git), the release is created as a draft with every asset
and made public only once all of them are attached.

The image is pushed once every asset is attached, unchanged, and the registry must then give the
digest that the release sheet states. If that fails, what this run attached is deleted too, and
the notes, or the draft, stay as they are. The image comes last because a package version
cannot be taken back as an asset can. `skopeo` must already be signed in to the registry. Every
`gh` and `skopeo` call goes through one function, so the tests replace it with a fake.
"""
import json
import pathlib
import subprocess
import sys
import tempfile

USAGE = __doc__.split("\n\n", 2)[1]
NOT_FOUND = "release not found"
OPTIONS = ("--tag", "--assets", "--guide", "--image", "--reference", "--digest")


class PublishError(Exception):
    """A call that failed, so the publishing fails."""


def run_gh(arguments):
    """Run `gh` with the arguments; return its exit code, standard output and standard error."""
    completed = subprocess.run(["gh", *arguments], capture_output=True, text=True, check=False)
    return completed.returncode, completed.stdout, completed.stderr


def run_skopeo(arguments):
    """Run `skopeo` with the arguments; return what `run_gh` returns."""
    completed = subprocess.run(["skopeo", *arguments], capture_output=True, text=True, check=False)
    return completed.returncode, completed.stdout, completed.stderr


def push_image(archive, reference, digest, registry=run_skopeo):
    """Push the image layout archive as it is; the registry must give the digest expected."""
    code, _, error = registry(["copy", "--preserve-digests", f"oci-archive:{archive}",
                               f"docker://{reference}"])
    if code != 0:
        raise PublishError(f"skopeo copy failed: {error.strip()}")
    code, output, error = registry(["inspect", "--format", "{{.Digest}}", f"docker://{reference}"])
    if code != 0:
        raise PublishError(f"skopeo inspect failed: {error.strip()}")
    if output.strip() != digest:
        raise PublishError(f"CIN-4.7: {reference} is {output.strip()}, the sheet states {digest}")


def guide_line(guide):
    """Return the line of the notes that links the verification guide (CIN-4.5)."""
    return f"How to verify each file of this release: {guide}"


def call(github, arguments):
    """Run one `gh` call; return its standard output. Raise `PublishError` if it fails."""
    code, output, error = github(arguments)
    if code != 0:
        raise PublishError(f"gh {' '.join(arguments[:2])} failed: {error.strip()}")
    return output


def existing_release(tag, github):
    """Return the notes and the asset names of the release of the tag, or None if there is none."""
    code, output, error = github(["release", "view", tag, "--json", "body,assets"])
    if code != 0:
        if NOT_FOUND in error:
            return None
        raise PublishError(f"gh release view failed: {error.strip()}")
    release = json.loads(output)
    return release.get("body") or "", [asset["name"] for asset in release.get("assets") or []]


def remove_attached(tag, before, names, github):
    """Delete every asset of the names that the release holds now and did not hold before."""
    release = existing_release(tag, github)
    attached = release[1] if release else []
    for name in sorted(set(attached) & set(names) - set(before)):
        call(github, ["release", "delete-asset", tag, name, "--yes"])


def append_guide(tag, body, guide, github):
    """Append the guide line to the notes once; leave the notes unchanged if they have it."""
    line = guide_line(guide)
    if line in body:
        return
    notes = f"{body.rstrip()}\n\n{line}\n" if body.strip() else f"{line}\n"
    with tempfile.TemporaryDirectory() as directory:
        path = pathlib.Path(directory) / "notes.md"
        path.write_text(notes, encoding="utf-8")
        call(github, ["release", "edit", tag, "--notes-file", str(path)])


def attach_to_existing(tag, release, assets, guide, push, github):
    """Attach every asset and push the image; on failure, remove what was attached."""
    body, before = release
    names = [pathlib.Path(path).name for path in assets]
    try:
        call(github, ["release", "upload", tag, *assets])
        push()
    except PublishError:
        remove_attached(tag, before, names, github)
        raise
    append_guide(tag, body, guide, github)


def create_release(tag, assets, guide, push, github):
    """Create the release as a draft with every asset, push the image, then make it public."""
    call(github, [
        "release", "create", tag, "--verify-tag", "--draft", "--title", tag,
        "--notes", guide_line(guide), *assets,
    ])
    try:
        push()
    except PublishError:
        remove_attached(tag, [], [pathlib.Path(path).name for path in assets], github)
        raise
    call(github, ["release", "edit", tag, "--draft=false"])


def publish(tag, assets, guide, push, github=run_gh):
    """Publish the assets and, with `push`, the image; return 0, or 1 if a call failed."""
    try:
        release = existing_release(tag, github)
        if release is None:
            create_release(tag, assets, guide, push, github)
        else:
            attach_to_existing(tag, release, assets, guide, push, github)
    except PublishError as error:
        print(f"FAIL publish-release\nCIN-4.4: {error}")
        return 1
    print(f"OK   publish-release {tag}: {len(assets)} assets")
    return 0


def main(arguments):
    """Entry point: parse the options and publish the release."""
    pairs = dict(zip(arguments[0::2], arguments[1::2]))
    if len(arguments) != 2 * len(OPTIONS) or set(pairs) != set(OPTIONS):
        print(USAGE, file=sys.stderr)
        return 2
    listed = pathlib.Path(pairs["--assets"]).read_text(encoding="utf-8").splitlines()
    assets = [line for line in listed if line.strip()]

    def push():
        push_image(pairs["--image"], pairs["--reference"], pairs["--digest"])

    return publish(pairs["--tag"], assets, pairs["--guide"], push)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
