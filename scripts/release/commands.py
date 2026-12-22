"""Run the programs a release script needs, from the root of the repository."""
import pathlib
import subprocess
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent.parent


class ReleaseError(Exception):
    """A release file that cannot be made as CIN-4.8 states."""


def output_of(command, run=subprocess.run):
    """Return the standard output of a command; raise `ReleaseError` if it fails."""
    completed = run([str(part) for part in command], cwd=ROOT, capture_output=True, text=True,
                    check=False)
    if completed.returncode != 0:
        raise ReleaseError(f"{command[0]} {command[1]} failed: {completed.stderr.strip()}")
    return completed.stdout


def workspace_version(root=ROOT):
    """Return the version of `[workspace.package]` in `Cargo.toml`."""
    manifest = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))
    return manifest["workspace"]["package"]["version"]
