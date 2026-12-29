"""Install the packages of the check `mcp-conformance` (TST-3.3, CIN-1.14).

They are the official conformance suite of the Model Context Protocol and the client of an official
SDK, with every package they depend on. `scripts/mcp_conformance/package-lock.json` pins each one
with its integrity, and this program refuses a lock file where one lacks it. `npm ci` installs
exactly that list, compares each package with it and runs no script of any package. Nothing of it
enters the program, and all of it stays in the ignored directory `target/mcp-conformance/`.

Usage: install_mcp_tools.py. Needs Node 22 or later and the network.
"""
import json
import pathlib
import re
import shutil
import subprocess
import sys

import attempts
import workspace

SOURCE = workspace.REPOSITORY_ROOT / "scripts" / "mcp_conformance"
DESTINATION = workspace.REPOSITORY_ROOT / "target" / "mcp-conformance"
LOCK = "package-lock.json"
REGISTRY = "https://registry.npmjs.org/"
INTEGRITY = re.compile(r"^sha512-[A-Za-z0-9+/]{86}==$")
OLDEST_NODE = 22


class ToolsError(Exception):
    """Packages that cannot be installed as pinned."""


def unpinned(lock):
    """Return the packages of a lock file without the SHA-512 or the address of the registry."""
    return [
        name for name, package in lock["packages"].items()
        if name and not (INTEGRITY.match(package.get("integrity", ""))
                         and package.get("resolved", "").startswith(REGISTRY))
    ]


def run(command, directory):
    """Run `command` in `directory` and return what it wrote; raise if it fails."""
    try:
        completed = subprocess.run(command, cwd=directory, capture_output=True, text=True,
                                   check=False)
    except FileNotFoundError:
        raise ToolsError(f"{command[0]} is not installed") from None
    if completed.returncode != 0:
        raise ToolsError(f"{' '.join(command)}\n{completed.stdout}{completed.stderr}")
    return completed.stdout


def install(source, destination):
    """Copy the check of `source` to `destination` and install its packages there."""
    loose = unpinned(json.loads((source / LOCK).read_text(encoding="utf-8")))
    if loose:
        raise ToolsError(f"CIN-1.14: packages without their integrity: {', '.join(loose)}")
    node = run(["node", "--version"], source).strip()
    if int(node.removeprefix("v").split(".")[0]) < OLDEST_NODE:
        raise ToolsError(f"Node {node} is older than {OLDEST_NODE}")
    shutil.copytree(source, destination, dirs_exist_ok=True)
    npm = shutil.which("npm") or "npm"
    command = [npm, "ci", "--ignore-scripts", "--no-audit", "--no-fund"]
    attempts.attempt(lambda: run(command, destination), again=lambda error: "network" in str(error))


def main():
    """Entry point."""
    try:
        install(pathlib.Path(SOURCE), pathlib.Path(DESTINATION))
    except ToolsError as error:
        print(f"FAIL mcp-tools\n{error}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
