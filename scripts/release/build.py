"""Build the two programs of one platform of a release, reproducibly (CIN-4.3 step 2, CIN-4.8).

Usage: build.py <platform> <output directory>

It runs on a machine of that platform, with the pinned toolchain and the signed extensions
already fetched (`just ducklake`). The dependencies are fetched first, from `Cargo.lock`, tried
again when the network fails (CIN-4.3a); then nothing is downloaded. The paths of the checkout and of the cargo home are remapped, so the
programs do not depend on where the machine keeps them.

- Linux: the build runs in a container without network whose system has the GNU C library 2.28,
  pinned by digest, with the toolchain of this machine mounted. The C++ and GCC libraries are
  linked statically (`delivery/linux-libraries/`), so the programs need only the GNU C library.
- macOS: the programs run on macOS 14.
- Windows: the C runtime is linked statically, and the linker writes no time stamp
  and no PDB: a PDB records a temporary directory of `rustc` with a random name, and the program
  holds a hash of it, so two builds would differ. Nobody ships the PDB.
"""
import os
import pathlib
import shutil
import subprocess
import sys

import platforms
from commands import ROOT
from components import PROGRAM_CRATES
from containers import fetch_image
from documents import PROGRAMS

sys.path.append(str(ROOT / "scripts" / "ci"))
import attempts

# `manylinux_2_28` of the Python Packaging Authority: AlmaLinux 8, GNU C library 2.28, GCC 14. Not
# the one of 2.34: that is AlmaLinux 9, whose GNU C library 2.34 also has `_dl_find_object`, a symbol
# of 2.35 that its GCC library uses, so the programs would not start with another 2.34.
LINUX_IMAGE = (
    "quay.io/pypa/manylinux_2_28_x86_64"
    "@sha256:70ef1f19865cfe172f19bc340a8937d119f29a00822803ae3f1880a6e5ae4de7"
)
LINUX_LIBRARIES = pathlib.PurePosixPath("delivery") / "linux-libraries"
SEPARATOR = "\x1f"


def home(variable, default):
    """Return the directory of a variable such as `CARGO_HOME`, or its default in the home."""
    return pathlib.Path(os.environ.get(variable) or pathlib.Path.home() / default)


def rust_flags(platform, root, cargo_home):
    """Return the compiler flags of the platform."""
    flags = [f"--remap-path-prefix={root}=/accipiter", f"--remap-path-prefix={cargo_home}=/cargo"]
    if platform.system == "linux":
        flags.append(f"-Lnative={root / LINUX_LIBRARIES}")
    if platform.system == "windows":
        flags += ["-Ctarget-feature=+crt-static", "-Clink-arg=/Brepro",
                  "-Clink-arg=/DEBUG:NONE"]
    return flags


def environment(platform, root, cargo_home):
    """Return the variables of the build of the platform."""
    variables = {
        "CARGO_ENCODED_RUSTFLAGS": SEPARATOR.join(rust_flags(platform, root, cargo_home)),
        "CARGO_INCREMENTAL": "0",
    }
    if platform.system != "windows":
        maps = f"-ffile-prefix-map={root}=/accipiter -ffile-prefix-map={cargo_home}=/cargo"
        target = platform.rust_target.replace("-", "_")
        variables |= {f"CFLAGS_{target}": maps, f"CXXFLAGS_{target}": maps}
    if platform.system == "macos":
        variables["MACOSX_DEPLOYMENT_TARGET"] = ".".join(map(str, platforms.MACOS_MINIMUM))
    return variables


def build_command(platform):
    """Return the `cargo build` command of the platform."""
    packages = [argument for package in PROGRAM_CRATES for argument in ("-p", package)]
    return ["cargo", "build", "--release", "--locked", "--offline", *packages,
            "--target", platform.rust_target]


def in_container(command, variables, directories, path):
    """Return the `docker run` command that runs a command with the directories mounted at the
    same paths, as the user of this machine and without network."""
    mounts = [f"--volume={directory}:{directory}" for directory in directories]
    values = [f"--env={name}={value}" for name, value in sorted(variables.items())]
    return ["docker", "run", "--rm", "--network=none", f"--user={os.getuid()}:{os.getgid()}",
            f"--workdir={directories[0]}", *mounts, *values, LINUX_IMAGE,
            "bash", "-c", f'PATH="{path}:$PATH" exec "$@"', "build", *command]


def fetch_dependencies(run=subprocess.run):
    """Download the dependencies of `Cargo.lock`, at most three times (CIN-4.3a). Cargo checks
    each one against the lock file."""
    attempts.attempt(lambda: run(["cargo", "fetch", "--locked"], cwd=ROOT, check=True),
                     lambda error: isinstance(error, subprocess.CalledProcessError))


def build(platform, output, run=subprocess.run):
    """Build the programs of the platform and copy them into the output directory."""
    cargo_home, rustup_home = home("CARGO_HOME", ".cargo"), home("RUSTUP_HOME", ".rustup")
    target = ROOT / (os.environ.get("CARGO_TARGET_DIR") or "target")
    variables = environment(platform, ROOT, cargo_home) | {"CARGO_TARGET_DIR": str(target)}
    fetch_dependencies(run)
    command = build_command(platform)
    if platform.system == "linux":
        variables |= {"CARGO_HOME": str(cargo_home), "RUSTUP_HOME": str(rustup_home),
                      "HOME": "/tmp"}
        target.mkdir(parents=True, exist_ok=True)
        directories = (ROOT, cargo_home, rustup_home, target)
        fetch_image(LINUX_IMAGE)
        run(in_container(command, variables, directories, cargo_home / "bin"), check=True)
    else:
        run(command, cwd=ROOT, env={**os.environ, **variables}, check=True)
    output.mkdir(parents=True, exist_ok=True)
    for program in PROGRAMS:
        name = program + platform.program_suffix
        shutil.copyfile(target / platform.rust_target / "release" / name, output / name)


def main(arguments):
    """Entry point."""
    if len(arguments) != 2:
        print(__doc__.split("\n\n")[1], file=sys.stderr)
        return 2
    build(platforms.platform(arguments[0]), pathlib.Path(arguments[1]))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
