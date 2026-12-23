"""The container image of a release, an OCI image layout archive (CIN-4.7).

Usage: image.py digest <archive>   prints the digest of its manifest.

The image has the base layers of `delivery/image-base.toml`, fetched by digest and unchanged, and
one layer with the programs of the Linux archive, byte for byte, their license texts and the empty
directories of the places, owned by the user of the image. Nothing is run to build it, so the
same commit gives the same bytes and the same digest.
"""
import datetime
import gzip
import hashlib
import io
import json
import sys
import tarfile
import tomllib
import urllib.request

from archive import DIRECTORY_MODE, FILE_MODE, PRIVATE_MODE, PROGRAM_MODE, compressed, tar_entry
from commands import ROOT, ReleaseError

sys.path.append(str(ROOT / "scripts" / "ci"))
import attempts

USER = 65532
PROGRAM_DIRECTORY = "/usr/local/bin"
PROGRAM_PATH = f"{PROGRAM_DIRECTORY}/accipiter"
CONFIGURATION = "/etc/accipiter/accipiter.toml"
PLACES = tuple(f"/var/lib/accipiter/{name}" for name in ("durable", "seals", "work", "tmp"))
DOCUMENTS = "/usr/share/doc/accipiter"
REPOSITORY = "https://github.com/eribertocz/accipiter"
MANIFEST_TYPE = "application/vnd.oci.image.manifest.v1+json"
IMAGE_NAME = "ghcr.io/eribertocz/accipiter"
CONFIGURATION_TYPE = "application/vnd.oci.image.config.v1+json"
LAYER_TYPE = "application/vnd.oci.image.layer.v1.tar+gzip"
INDEX_TYPE = "application/vnd.oci.image.index.v1+json"
SECOND = 1_000_000_000
TIMEOUT_SECONDS = 60


def digest_of(content):
    """Return the digest of bytes, `sha256:<hexadecimal>`."""
    return "sha256:" + hashlib.sha256(content).hexdigest()


def fetch(address, token=None):
    """Return the bytes of an https address, tried again when the network fails."""
    request = urllib.request.Request(address)
    if token:
        # Not sent to the storage host that the registry redirects a blob to.
        request.add_unredirected_header("Authorization", f"Bearer {token}")

    def once():
        with urllib.request.urlopen(request, timeout=TIMEOUT_SECONDS) as response:
            return response.read()

    return attempts.attempt(once)


def base_layers(root=ROOT, read=fetch):
    """Return the base layers, each checked against its pinned digest."""
    base = tomllib.loads((root / "delivery" / "image-base.toml").read_text(encoding="utf-8"))
    registry, repository = base["registry"], base["repository"]
    scope = f"service={registry}&scope=repository:{repository}:pull"
    token = json.loads(read(f"https://{registry}/v2/token?{scope}"))["token"]
    layers = []
    for layer in base["layer"]:
        content = read(f"https://{registry}/v2/{repository}/blobs/{layer['digest']}", token)
        if digest_of(content) != layer["digest"]:
            raise ReleaseError(f"CIN-4.7: the base layer of {layer['holds']} has another digest")
        layers.append(content)
    return layers


def program_layer(programs, license_text, notices, modified):
    """Return the layer of Accipiter: its places, its programs and its license texts."""
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode="w", format=tarfile.USTAR_FORMAT) as layer:
        directories = [("/etc/accipiter", DIRECTORY_MODE, 0),
                       (PLACES[0].rsplit("/", 1)[0], DIRECTORY_MODE, 0)]
        directories += [(place, PRIVATE_MODE, USER) for place in PLACES]
        for path, mode, owner in directories:
            information = tar_entry(path.lstrip("/"), mode, modified, owner=owner)
            information.type = tarfile.DIRTYPE
            layer.addfile(information)
        files = [(f"{PROGRAM_DIRECTORY}/{name}", content, PROGRAM_MODE)
                 for name, content in sorted(programs.items())]
        files += [(f"{DOCUMENTS}/LICENSE", license_text, FILE_MODE),
                  (f"{DOCUMENTS}/NOTICES", notices, FILE_MODE)]
        for path, content, mode in files:
            information = tar_entry(path.lstrip("/"), mode, modified, len(content))
            layer.addfile(information, io.BytesIO(content))
    return compressed(raw.getvalue())


def configuration(version, commit, modified, layers):
    """Return the image configuration: the user, the command, the places and the health check."""
    created = datetime.datetime.fromtimestamp(modified, datetime.UTC)
    probe = [PROGRAM_PATH, "probe", "--config", CONFIGURATION]
    return {
        "created": created.strftime("%Y-%m-%dT%H:%M:%SZ"),
        "architecture": "amd64",
        "os": "linux",
        "config": {
            "User": f"{USER}:{USER}",
            "Env": [f"PATH={PROGRAM_DIRECTORY}:/usr/bin:/bin",
                    "SSL_CERT_FILE=/etc/ssl/certs/ca-certificates.crt"],
            "Entrypoint": [PROGRAM_PATH],
            "Cmd": ["serve", "--config", CONFIGURATION],
            "Volumes": {place: {} for place in PLACES},
            "WorkingDir": "/",
            "StopSignal": "SIGTERM",
            "Healthcheck": {"Test": ["CMD", *probe], "Interval": 30 * SECOND,
                            "Timeout": 5 * SECOND, "StartPeriod": 60 * SECOND, "Retries": 3},
            "Labels": {
                "org.opencontainers.image.source": REPOSITORY,
                "org.opencontainers.image.version": version,
                "org.opencontainers.image.revision": commit,
                "org.opencontainers.image.licenses": "Apache-2.0",
            },
        },
        "rootfs": {"type": "layers",
                   "diff_ids": [digest_of(gzip.decompress(layer)) for layer in layers]},
    }


def json_bytes(document):
    """Return a document as compact JSON."""
    return json.dumps(document, separators=(",", ":")).encode("utf-8")


def descriptor(media_type, content):
    """Return the OCI descriptor of a blob."""
    return {"mediaType": media_type, "digest": digest_of(content), "size": len(content)}


def layout(version, image_configuration, layers, modified):
    """Return the image layout archive and the digest of its manifest."""
    settings = json_bytes(image_configuration)
    manifest = json_bytes({
        "schemaVersion": 2,
        "mediaType": MANIFEST_TYPE,
        "config": descriptor(CONFIGURATION_TYPE, settings),
        "layers": [descriptor(LAYER_TYPE, layer) for layer in layers],
    })
    index = json_bytes({"schemaVersion": 2, "mediaType": INDEX_TYPE, "manifests": [{
        **descriptor(MANIFEST_TYPE, manifest),
        "platform": {"architecture": "amd64", "os": "linux"},
        # The second name is the one `docker load` gives the image.
        "annotations": {"org.opencontainers.image.ref.name": version,
                        "io.containerd.image.name": f"{IMAGE_NAME}:{version}"},
    }]})
    files = {"oci-layout": json_bytes({"imageLayoutVersion": "1.0.0"}), "index.json": index}
    for blob in (settings, manifest, *layers):
        files["blobs/sha256/" + digest_of(blob).removeprefix("sha256:")] = blob
    raw = io.BytesIO()
    with tarfile.open(fileobj=raw, mode="w", format=tarfile.USTAR_FORMAT) as archive:
        # `skopeo` gives a directory without an entry to root, which an ordinary user cannot do.
        for name in ("blobs", "blobs/sha256"):
            information = tar_entry(name, DIRECTORY_MODE, modified)
            information.type = tarfile.DIRTYPE
            archive.addfile(information)
        for name, content in sorted(files.items()):
            archive.addfile(tar_entry(name, FILE_MODE, modified, len(content)),
                            io.BytesIO(content))
    return raw.getvalue(), digest_of(manifest)


def image(version, commit, modified, layers):
    """Return the image layout archive of the layers and the digest of its manifest."""
    settings = configuration(version, commit, modified, layers)
    return layout(version, settings, layers, modified)


def archive_digest(path):
    """Return the digest of the one manifest of an image layout archive."""
    with tarfile.open(path) as archive:
        manifests = json.load(archive.extractfile("index.json"))["manifests"]
    if len(manifests) != 1:
        raise ReleaseError("CIN-4.7: the image layout names more than one manifest")
    return manifests[0]["digest"]


if __name__ == "__main__":
    if len(sys.argv) != 3 or sys.argv[1] != "digest":
        sys.exit("usage: image.py digest <archive>")
    print(archive_digest(sys.argv[2]))
