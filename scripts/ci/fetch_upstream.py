"""Fetch the upstream test data at the commits Accipiter pins (TST-3.5).

Each project is fetched by git into the ignored directory `target/upstream/<project>/<commit>/`
and the fetched commit is verified; nothing of it is ever committed into Accipiter. A directory
that already holds the verified commit is kept as it is.

Without network access the fetch fails. Outside CI that prints one `skip` line and exits 0, so
the tests that need the data skip; with `CI` set it fails, since in CI the data is required.
"""
import os
import pathlib
import shutil
import subprocess
import sys

import workspace

# The pinned commits: Mergus as TST-3.5 states it, Menura as TEC-3 states it.
PROJECTS = {
    "mergus": ("https://github.com/eribertocz/mergus", "d69708fd3ab479961c95923de346d6f1cbad10ba"),
    "menura": ("https://github.com/eribertocz/menura", "eee4a1b059b37b569ba2580816ba82cced80f5be"),
}


def destination(root, project, commit):
    """Return the directory of one project at one commit."""
    return root / "target" / "upstream" / project / commit


def git(directory, *arguments):
    """Run git in `directory`; return the completed process, output captured."""
    return subprocess.run(
        ["git", "-C", str(directory), *arguments],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        check=False,
    )


def fetched_commit(directory):
    """Return the commit checked out in `directory`, or None when there is none."""
    if not (directory / ".git").exists():
        return None
    completed = git(directory, "rev-parse", "HEAD")
    return completed.stdout.strip() if completed.returncode == 0 else None


def fetch(directory, url, commit):
    """Fetch `commit` of `url` into `directory`; return a message on failure, else None."""
    if fetched_commit(directory) == commit:
        return None
    shutil.rmtree(directory, ignore_errors=True)
    directory.mkdir(parents=True)
    for arguments in (
        ("init", "--quiet"),
        ("fetch", "--quiet", "--depth", "1", url, commit),
        ("checkout", "--quiet", "--detach", "FETCH_HEAD"),
    ):
        completed = git(directory, *arguments)
        if completed.returncode != 0:
            return f"git {arguments[0]} failed for {url}"
    if fetched_commit(directory) != commit:
        return f"{url}: the fetched commit is not {commit}"
    return None


def main(arguments):
    """Entry point: fetch every project; return 1 on a failure in CI."""
    root = workspace.root_from_arguments(arguments)
    failures = []
    for project, (url, commit) in sorted(PROJECTS.items()):
        message = fetch(destination(root, project, commit), url, commit)
        if message:
            failures.append(message)
    if not failures:
        return 0
    if os.environ.get("CI"):
        print("\n".join(failures))
        return 1
    print(f"skip upstream ({failures[0]})")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
