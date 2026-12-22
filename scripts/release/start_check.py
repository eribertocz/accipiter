"""Start the Linux files of a release where they must start (CIN-4.7, CIN-4.8).

Usage: start_check.py --files <directory>

- The programs of the archive, in containers of Ubuntu 22.04, Debian 12 and a Red Hat 9
  equivalent, as published and with nothing added.
- The image, with its own user, its own command and its own volumes.

Each one runs `serve` with `delivery/start-check/accipiter.toml`, an unprivileged user, a
read-only root file system and only the memory that the release sheet states, and must answer 200
to `GET /healthz` and `GET /readyz` (API-9.1, API-9.2). A replica is ready only with a worker
process ready. It prints the most memory each container used and the size of what it wrote.
"""
import argparse
import base64
import contextlib
import json
import pathlib
import secrets
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.error
import urllib.request

import image
import platforms
import sheet
from commands import ROOT, ReleaseError, output_of, workspace_version

SYSTEMS = {
    "Ubuntu 22.04": "mirror.gcr.io/library/ubuntu"
                    "@sha256:f8094bc50f643efc04935a4bc01e4050c7e117cfaefc6653c8215aa876f7762f",
    "Debian 12": "mirror.gcr.io/library/debian"
                 "@sha256:b67460dbc208490b4a9bc304fbf64bdbba683ac535343686e2fe5639eeffd9e6",
    "AlmaLinux 9": "quay.io/almalinuxorg/9-minimal"
                   "@sha256:3e24285c7341003c4448ce0a9c3295e3736bcb1a21c47220b32a87cd3716b621",
}
# The system whose tools give the secrets their owner and measure the places.
TOOLS = SYSTEMS["Debian 12"]
CONFIGURATION = ROOT / "delivery" / "start-check" / "accipiter.toml"
SECRETS = "/run/secrets/accipiter"
SIGNING_KEYS = ("accipiter_receipt_key", "accipiter_session_key", "accipiter_audit_seal_key")
PORT = 8443
READY_SECONDS = 60
MEBIBYTE = 1024 * 1024


def write_secrets(directory):
    """Write new invented secrets, readable only by the user of the image (OPS-4.1)."""
    directory.mkdir()
    for name in SIGNING_KEYS:
        output_of(["openssl", "genpkey", "-algorithm", "ed25519", "-out", directory / name])
    master = base64.urlsafe_b64encode(secrets.token_bytes(32)).decode("ascii").rstrip("=")
    (directory / "accipiter_audit_master_key").write_text(master, encoding="ascii")
    (directory / "mergus_catalog_read").write_text("invented\ninvented\n", encoding="ascii")
    output_of(["docker", "run", "--rm", "--network=none", f"--volume={directory}:/secrets", TOOLS,
               "sh", "-c", f"chmod 0700 /secrets && chmod 0600 /secrets/* && "
                           f"chown -R {image.USER}:{image.USER} /secrets"])


def options(secrets_directory, memory_mib):
    """Return the `docker run` options that every container has."""
    return ["--read-only", "--cap-drop=ALL", "--security-opt=no-new-privileges",
            f"--memory={memory_mib}m", f"--memory-swap={memory_mib}m",
            f"--publish=127.0.0.1::{PORT}",
            f"--volume={CONFIGURATION}:{image.CONFIGURATION}:ro",
            f"--volume={secrets_directory}:{SECRETS}:ro"]


def system_command(system, programs, shared):
    """Return the `docker run` arguments that serve the programs of the archive in a system."""
    owner = f"uid={image.USER},gid={image.USER},mode=0700"
    places = [f"--tmpfs={place}:{owner}" for place in image.PLACES]
    return [*shared, f"--user={image.USER}:{image.USER}", *places,
            f"--volume={programs}:/opt/accipiter:ro", system,
            "/opt/accipiter/accipiter", "serve", "--config", image.CONFIGURATION]


def answers(address):
    """Return the status that an address answers, or None while it does not answer."""
    try:
        with urllib.request.urlopen(address, timeout=5) as response:
            return response.status
    except urllib.error.HTTPError as error:
        return error.code
    except OSError:
        return None


def wait_until_ready(container):
    """Wait until both health checks of a container answer 200."""
    published = output_of(["docker", "port", container, str(PORT)]).splitlines()[0]
    last = time.monotonic() + READY_SECONDS
    status = {}
    while time.monotonic() < last:
        status = {path: answers(f"http://{published}/{path}") for path in ("healthz", "readyz")}
        if set(status.values()) == {200}:
            return
        if output_of(["docker", "inspect", "--format={{.State.Running}}", container]) != "true\n":
            break
        time.sleep(0.5)
    logs = subprocess.run(["docker", "logs", container], capture_output=True, text=True,
                          check=False)
    raise ReleaseError(f"not ready: {status}\n{logs.stdout}{logs.stderr}".rstrip())


def most_memory(container):
    """Return the most memory that a container used, in MiB, from its control group."""
    process = output_of(["docker", "inspect", "--format={{.State.Pid}}", container]).strip()
    group = pathlib.Path(f"/proc/{process}/cgroup").read_text(encoding="ascii")
    path = group.strip().rsplit("::", 1)[-1].lstrip("/")
    peak = pathlib.Path("/sys/fs/cgroup") / path / "memory.peak"
    return int(peak.read_text(encoding="ascii")) // MEBIBYTE if peak.is_file() else None


@contextlib.contextmanager
def running(arguments):
    """Run a container for the time of the block, then remove it with its volumes."""
    container = output_of(["docker", "run", "--detach", *arguments]).strip()
    try:
        yield container
    finally:
        output_of(["docker", "rm", "--force", "--volumes", container])


def unpack(archive, directory):
    """Unpack the archive of the Linux programs."""
    with tarfile.open(archive) as opened:
        opened.extractall(directory, filter="data")


def load_image(archive):
    """Load the image into Docker, check its user, and return its name."""
    loaded = output_of(["docker", "load", "--quiet", "--input", archive]).split()[-1]
    user = output_of(["docker", "inspect", "--format={{.Config.User}}", loaded]).strip()
    if user != f"{image.USER}:{image.USER}":
        raise ReleaseError(f"CIN-4.7: the image runs as {user}")
    return loaded


def check_programs(container, programs):
    """Check that the image holds the programs of the archive, byte for byte."""
    with tempfile.TemporaryDirectory() as directory:
        for name in ("accipiter", "accipiter-worker"):
            copy = pathlib.Path(directory) / name
            output_of(["docker", "cp", f"{container}:{image.PROGRAM_DIRECTORY}/{name}", copy])
            if sheet.sha256_of(copy) != sheet.sha256_of(programs / name):
                raise ReleaseError(f"CIN-4.7: {name} differs between the image and the archive")


def check_answer(program, system, *arguments):
    """Run one short command of the programs in a system; return whether it exits 0."""
    command = ["docker", "run", "--rm", "--network=none", "--read-only",
               f"--volume={program}:/opt/accipiter:ro",
               f"--volume={CONFIGURATION}:{image.CONFIGURATION}:ro", system,
               "/opt/accipiter/accipiter", *arguments]
    return subprocess.run(command, capture_output=True, check=False).returncode == 0


def start_everywhere(files, version, work):
    """Start the programs in every system, then the image."""
    start = sheet.stem(version, platforms.IMAGE_PLATFORM)
    stated = json.loads((files / sheet.sheet_name(version)).read_text(encoding="utf-8"))
    programs, secrets_directory = work / "programs", work / "secrets"
    unpack(files / f"{start}.tar.gz", programs)
    write_secrets(secrets_directory)
    shared = options(secrets_directory, stated["resources"]["memory_mib"])
    for name, system in SYSTEMS.items():
        if not check_answer(programs, system, "check", "--config", image.CONFIGURATION):
            raise ReleaseError(f"CIN-4.8: accipiter check does not run in {name}")
        with running(system_command(system, programs, shared)) as container:
            wait_until_ready(container)
            print(f"ok {name}: most memory {most_memory(container)} MiB")
    loaded = load_image(files / sheet.image_name(version))
    with running([*shared, loaded]) as container:
        check_programs(container, programs)
        wait_until_ready(container)
        written = output_of(["docker", "run", "--rm", "--network=none", "--user=0:0",
                             f"--volumes-from={container}:ro", TOOLS, "du", "-sm", *image.PLACES])
        print(f"ok image: most memory {most_memory(container)} MiB; MiB written:\n{written}", end="")


def main(arguments):
    """Entry point."""
    parser = argparse.ArgumentParser(description="Start the Linux files of a release.")
    parser.add_argument("--files", type=pathlib.Path, required=True)
    files = parser.parse_args(arguments).files.resolve()
    work = pathlib.Path(tempfile.mkdtemp())
    try:
        start_everywhere(files, workspace_version(), work)
    except ReleaseError as error:
        print(f"FAIL start-check\n{error}")
        return 1
    finally:
        # The secrets belong to the user of the image, so a container removes them.
        output_of(["docker", "run", "--rm", "--network=none", f"--volume={work}:/work", TOOLS,
                   "rm", "-rf", "/work/secrets"])
        shutil.rmtree(work)
    print("ok start-check")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
