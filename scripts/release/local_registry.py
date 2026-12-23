"""Give Docker the image of a release through a registry, as an installer receives it (CIN-4.7).

The archive is an OCI image layout. Only the containerd image store of Docker loads one; the classic
store wants a `manifest.json`, which the archive does not have. So the archive goes, unchanged and
with the function that publishes it, to a registry that lives for the time of the check, and Docker
pulls it by the digest of the release sheet. Both stores do that, and both check the digest.
"""
import pathlib
import sys
import tempfile
import time

from commands import ROOT, ReleaseError, output_of
from containers import answers, fetch_image, running

sys.path.append(str(ROOT / "scripts" / "ci"))
import publish_release

# registry 2.8.3.
REGISTRY = ("mirror.gcr.io/library/registry"
            "@sha256:a3d8aaa63ed8681a604f1dea0aa03f100d5895b6a58ace528858a7b332415373")
PORT = 5000
READY_SECONDS = 30


def plain_http(address):
    """Return the `registries.conf` that allows one address of this machine without TLS."""
    return f'[[registry]]\nlocation = "{address}"\ninsecure = true\n'


def push(archive, address, digest, skopeo=publish_release.run_skopeo):
    """Push the archive as a release does, and return its name by digest in the registry."""
    with tempfile.TemporaryDirectory() as directory:
        settings = pathlib.Path(directory) / "registries.conf"
        settings.write_text(plain_http(address), encoding="utf-8")

        def registry(arguments):
            return skopeo(["--registries-conf", str(settings), *arguments])

        try:
            publish_release.push_image(archive, f"{address}/accipiter:check", digest, registry)
        except publish_release.PublishError as error:
            raise ReleaseError(str(error)) from error
    return f"{address}/accipiter@{digest}"


def wait_for(address):
    """Wait until the registry answers."""
    last = time.monotonic() + READY_SECONDS
    while answers(f"http://{address}/v2/") != 200:
        if time.monotonic() > last:
            raise ReleaseError("the local registry does not answer")
        time.sleep(0.2)


def pull(archive, digest):
    """Push the archive to a registry of this machine only, pull it by digest, return its name."""
    fetch_image(REGISTRY)
    with running([f"--publish=127.0.0.1::{PORT}", REGISTRY]) as container:
        address = output_of(["docker", "port", container, str(PORT)]).split()[0]
        wait_for(address)
        name = push(archive, address, digest)
        output_of(["docker", "pull", "--quiet", name])
    return name
