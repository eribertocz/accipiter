"""Build the program that the conformance suite runs, with the clock of the case (CFS-3.11).

No product code can change its clock, so the suite builds a program of its own from the sources of
this commit: a copy of them in `target/conformance/source`, in which the one file that reads the
system time, `crates/accipiter-ports/src/clock/system.rs`, is moved to `system/real.rs` and
`crates/accipiter-conformance/clock/injected.rs` takes its place. Nothing else differs. The copy
keeps the times of the files and is written again only where it changed, and it shares the compiled
third-party dependencies of `target/`, so only the crates of the workspace are compiled again.
Cargo would take a crate of the copy for the same crate of the repository, and could link the clock
of the one into the program of the other: the copy is built with an option of its own for the crate
of the clock, `SEPARATE`, so that it and everything that depends on it are compiled apart.

The two programs, `accipiter` and `accipiter-worker`, are then moved to `target/conformance/bin`,
so that none of them stays where the ordinary build leaves its own, and the ordinary ones are built.

Usage: conformance_program.py.
"""
import os
import pathlib
import shutil
import subprocess
import sys

import workspace

PRODUCT = ("accipiter-program", "accipiter-worker")
PROGRAMS = ("accipiter", "accipiter-worker")
# What the build reads, files and directories, relative to the repository.
SOURCES = (
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    "crates",
    "extensions",
    "spec",
)
REAL_CLOCK = pathlib.PurePosixPath("crates/accipiter-ports/src/clock/system.rs")
REAL_CLOCK_MOVED = pathlib.PurePosixPath("crates/accipiter-ports/src/clock/system/real.rs")
INJECTED_CLOCK = pathlib.PurePosixPath("crates/accipiter-conformance/clock/injected.rs")

# It changes how the crate of the clock is divided to compile it, and nothing of what it does.
SEPARATE = ("--config", 'profile.dev.package."accipiter-ports".codegen-units=1')


def source_files(root):
    """Return where each file of the copy comes from, by its path in the copy."""
    files = {}
    for name in SOURCES:
        path = root / name
        found = [path] if path.is_file() else sorted(path.rglob("*"))
        for file in found:
            if file.is_file():
                files[pathlib.PurePosixPath(file.relative_to(root).as_posix())] = file
    files[REAL_CLOCK_MOVED] = files[REAL_CLOCK]
    files[REAL_CLOCK] = files[INJECTED_CLOCK]
    return files


def differs(source, copy):
    """Whether `copy` is missing or is not the file `source` as it is now."""
    if not copy.is_file():
        return True
    there, here = copy.stat(), source.stat()
    return (there.st_size, there.st_mtime_ns) != (here.st_size, here.st_mtime_ns)


def copy_sources(root, destination):
    """Make `destination` the copy of the sources of `root`, writing only what changed."""
    files = source_files(root)
    for name, source in files.items():
        copy = destination / name
        if differs(source, copy):
            copy.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source, copy)
    for copy in sorted(destination.rglob("*")):
        name = pathlib.PurePosixPath(copy.relative_to(destination).as_posix())
        if copy.is_file() and name not in files:
            copy.unlink()


def build(directory, target, options=()):
    """Build the two programs of the workspace in `directory` into `target`, with `options`."""
    packages = [argument for package in PRODUCT for argument in ("-p", package)]
    subprocess.run(
        ["cargo", "build", "--locked", *options, *packages],
        cwd=directory,
        env={**os.environ, "CARGO_TARGET_DIR": str(target)},
        check=True,
    )


def main():
    """Entry point."""
    root = workspace.REPOSITORY_ROOT
    target = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", root / "target")).resolve()
    place = root / "target" / "conformance"
    copy_sources(root, place / "source")
    programs = place / "bin"
    programs.mkdir(parents=True, exist_ok=True)
    build(place / "source", target, SEPARATE)
    suffix = ".exe" if sys.platform == "win32" else ""
    for program in PROGRAMS:
        os.replace(target / "debug" / f"{program}{suffix}", programs / f"{program}{suffix}")
    build(root, target)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except subprocess.CalledProcessError as error:
        sys.exit(f"the build failed with the exit code {error.returncode}")
