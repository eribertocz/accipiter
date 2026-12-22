"""Start the Linux files of a release where they must start (CIN-4.7, CIN-4.8).

Usage: start_check.py --files <directory>

- The programs of the archive, in containers of Ubuntu 22.04, Debian 12 and a Red Hat 9
  equivalent: `accipiter --version` with nothing added (ADM-10.1), then `serve`. Some of those
  systems come without certificate authorities, which `serve` reads, so it gets those of this
  machine.
- The image, pulled by the digest of the release sheet (`local_registry.py`), with its own user,
  command, volumes and authorities, and nothing added.

Each one runs with an unprivileged user, a read-only root file system and only the memory that the
release sheet states. `serve`, with `delivery/start-check/accipiter.toml`, must answer 200 to
`GET /healthz` and `GET /readyz` (API-9.1, API-9.2), and `accipiter probe` must exit 0 inside the
container (ADM-10.2); in the image, the health check of the image itself runs it. A replica without a publication has no worker
process, so `accipiter-worker` then gets its start order here, as the main process sends it: it must
load the engine and both signed extensions, which need more libraries than the programs, and answer
its version (EXD-2.2, EXD-2.4). It prints the most memory each container used.
"""
import argparse
import base64
import json
import pathlib
import secrets
import shutil
import struct
import subprocess
import sys
import tarfile
import tempfile
import time

import components
import image
import local_registry
import platforms
import sheet
from commands import ROOT, ReleaseError, output_of, workspace_version
from containers import answers, fetch_image, running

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
ENCRYPTION_KEYS = ("accipiter_audit_master_key", "accipiter_owner_digest_key")
AUTHORITIES = "/etc/ssl/certs/ca-certificates.crt"
PORT = 8443
READY_SECONDS = 60
MEBIBYTE = 1024 * 1024
# The most memory of a control group, in its second version and in its first.
PEAK_FILES = ("{group}/memory.peak", "memory/{group}/memory.max_usage_in_bytes")
WORKER_PLACES = ("/var/lib/accipiter/tmp/worker", "/var/lib/accipiter/tmp/extensions")
MESSAGE = 1


def write_secrets(directory):
    """Write new invented secrets, readable only by the user of the image (OPS-4.1)."""
    directory.mkdir()
    for name in SIGNING_KEYS:
        output_of(["openssl", "genpkey", "-algorithm", "ed25519", "-out", directory / name])
    for name in ENCRYPTION_KEYS:
        key = base64.urlsafe_b64encode(secrets.token_bytes(32)).decode("ascii").rstrip("=")
        (directory / name).write_text(key, encoding="ascii")
    (directory / "mergus_catalog_read").write_text("invented\ninvented\n", encoding="ascii")
    output_of(["docker", "run", "--rm", "--network=none", f"--volume={directory}:/secrets", TOOLS,
               "sh", "-c", f"chmod 0700 /secrets && chmod 0600 /secrets/* && "
                           f"chown -R {image.USER}:{image.USER} /secrets"])


def confined(memory_mib):
    """Return the `docker run` options that confine every container."""
    return ["--read-only", "--cap-drop=ALL", "--security-opt=no-new-privileges",
            f"--memory={memory_mib}m", f"--memory-swap={memory_mib}m"]


def serving(secrets_directory):
    """Return the `docker run` options of a container that runs `serve`."""
    return [f"--publish=127.0.0.1::{PORT}",
            f"--volume={CONFIGURATION}:{image.CONFIGURATION}:ro",
            f"--volume={secrets_directory}:{SECRETS}:ro"]


def temporary(places):
    """Return the options that give an unprivileged user empty places; the signed extensions are
    loaded from one of them, so they allow execution."""
    owner = f"uid={image.USER},gid={image.USER},mode=0700,exec"
    return [f"--user={image.USER}:{image.USER}", *(f"--tmpfs={place}:{owner}" for place in places)]


def installed(programs):
    """Return the options that install the programs of the archive in a system."""
    return [f"--volume={programs}:/opt/accipiter:ro", f"--volume={AUTHORITIES}:/opt/authorities.crt:ro",
            "--env=SSL_CERT_FILE=/opt/authorities.crt"]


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
    """Return the most memory that a running container used, in MiB, from its control group."""
    process = output_of(["docker", "inspect", "--format={{.State.Pid}}", container]).strip()
    groups = pathlib.Path(f"/proc/{process}/cgroup").read_text(encoding="ascii").splitlines()
    group = next(line for line in groups if line.startswith("0::")).removeprefix("0::/")
    for name in PEAK_FILES:
        path = pathlib.Path("/sys/fs/cgroup") / name.format(group=group)
        if path.is_file():
            return int(path.read_text(encoding="ascii")) // MEBIBYTE
    raise ReleaseError("the memory of a container cannot be read")


def start_order(version):
    """Return the first message of the main process to a worker, as one frame (EXD-1.4)."""
    order = {"start": {"expected_engine_version": version, "preparation": {
        "resources": {"memory_bytes": 256 * MEBIBYTE, "threads": 1,
                      "temporary_bytes": 512 * MEBIBYTE},
        "temporary_directory": WORKER_PLACES[0], "extension_root": WORKER_PLACES[1],
        "source_locations": []}}}
    content = json.dumps(order).encode("utf-8")
    return struct.pack("<BI", MESSAGE, len(content)) + content


def start_worker(arguments):
    """Start a worker process in a container and return the most memory it used, in MiB."""
    version = f"v{components.engine_version(ROOT)}"
    command = ["docker", "run", "--interactive", "--rm", "--network=none", "--cidfile"]
    with tempfile.TemporaryDirectory() as directory:
        identifier = pathlib.Path(directory) / "container"
        with subprocess.Popen([*command, str(identifier), *map(str, arguments)],
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE) as worker:
            worker.stdin.write(start_order(version))
            worker.stdin.flush()
            kind_and_length = worker.stdout.read(5)
            size = struct.unpack("<BI", kind_and_length)[1] if len(kind_and_length) == 5 else 0
            answer = json.loads(worker.stdout.read(size) or b"{}")
            if answer.get("started", {}).get("engine_version") != version:
                worker.stdin.close()
                raise ReleaseError(f"EXD-2.4: the worker process does not start: {answer}")
            return most_memory(identifier.read_text(encoding="ascii"))


def unpack(archive, directory):
    """Unpack the archive of the Linux programs."""
    with tarfile.open(archive) as opened:
        opened.extractall(directory, filter="data")


def pull_image(archive, stated):
    """Pull the image by the digest of the sheet, check its user, and return its name."""
    digest = next(entry["image_digest"] for entry in stated["files"] if entry["role"] == "image")
    name = local_registry.pull(archive, digest)
    user = output_of(["docker", "inspect", "--format={{.Config.User}}", name]).strip()
    if user != f"{image.USER}:{image.USER}":
        raise ReleaseError(f"CIN-4.7: the image runs as {user}")
    return name


def wait_until_healthy(container):
    """Wait until Docker, with the health check that the image declares, finds it healthy."""
    last = time.monotonic() + READY_SECONDS
    status = "starting"
    while status == "starting" and time.monotonic() < last:
        time.sleep(0.5)
        status = output_of(["docker", "inspect", "--format={{.State.Health.Status}}",
                            container]).strip()
    if status != "healthy":
        raise ReleaseError(f"CIN-4.7: the health check of the image says {status}")


def check_programs(container, programs):
    """Check that the image holds the programs of the archive, byte for byte."""
    with tempfile.TemporaryDirectory() as directory:
        for name in ("accipiter", "accipiter-worker"):
            copy = pathlib.Path(directory) / name
            output_of(["docker", "cp", f"{container}:{image.PROGRAM_DIRECTORY}/{name}", copy])
            if sheet.sha256_of(copy) != sheet.sha256_of(programs / name):
                raise ReleaseError(f"CIN-4.7: {name} differs between the image and the archive")


def check_version(name, system, programs):
    """Check that `accipiter --version` answers in a system with nothing added (ADM-10.1)."""
    answer = output_of(["docker", "run", "--rm", "--network=none", "--read-only",
                        f"--volume={programs}:/opt/accipiter:ro", system,
                        "/opt/accipiter/accipiter", "--version"])
    if answer != f"accipiter {workspace_version()}\n":
        raise ReleaseError(f"ADM-10.1: accipiter --version prints {answer!r} in {name}")


def start_in_system(name, system, programs, secrets_directory, memory_mib):
    """Start the programs of the archive in one system."""
    check_version(name, system, programs)
    shared = [*confined(memory_mib), *installed(programs)]
    with running([*shared, *serving(secrets_directory), *temporary(image.PLACES), system,
                  "/opt/accipiter/accipiter", "serve", "--config",
                  image.CONFIGURATION]) as container:
        wait_until_ready(container)
        output_of(["docker", "exec", container, "/opt/accipiter/accipiter", "probe", "--config",
                   image.CONFIGURATION])
        used = most_memory(container)
    worker = start_worker([*shared, *temporary(WORKER_PLACES), system,
                           "/opt/accipiter/accipiter-worker"])
    print(f"ok {name}: most memory of serve {used} MiB, of a worker {worker} MiB")


def start_image(archive, stated, programs, secrets_directory):
    """Start the image as it is, then the worker process it holds."""
    name, memory_mib = pull_image(archive, stated), stated["resources"]["memory_mib"]
    with running([*confined(memory_mib), *serving(secrets_directory), name]) as container:
        check_programs(container, programs)
        wait_until_ready(container)
        wait_until_healthy(container)
        used = most_memory(container)
    worker = start_worker([*confined(memory_mib), *temporary(WORKER_PLACES), "--entrypoint",
                           f"{image.PROGRAM_DIRECTORY}/accipiter-worker", name])
    print(f"ok image: most memory of serve {used} MiB, of a worker {worker} MiB")


def start_everywhere(files, version, work):
    """Start the programs in every system, then the image."""
    start = sheet.stem(version, platforms.IMAGE_PLATFORM)
    stated = json.loads((files / sheet.sheet_name(version)).read_text(encoding="utf-8"))
    memory_mib = stated["resources"]["memory_mib"]
    programs, secrets_directory = work / "programs", work / "secrets"
    unpack(files / f"{start}.tar.gz", programs)
    for system in SYSTEMS.values():
        fetch_image(system)
    write_secrets(secrets_directory)
    for name, system in SYSTEMS.items():
        start_in_system(name, system, programs, secrets_directory, memory_mib)
    start_image(files / sheet.image_name(version), stated, programs, secrets_directory)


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
