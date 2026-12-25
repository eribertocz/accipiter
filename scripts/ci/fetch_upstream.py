"""Fetch the upstream test data at the commits Accipiter pins (TST-3.5).

Each project is fetched by git into the ignored directory `target/upstream/<project>/<commit>/`
and the fetched commit is verified; a fetch that fails is tried again (`attempts.py`); nothing of it is ever committed into Accipiter. A directory
that already holds the verified commit is kept as it is.

Without network access the fetch fails. Outside CI that prints one `skip` line and exits 0, so
the tests that need the data skip; with `CI` set it fails, since in CI the data is required.
"""
import os
import pathlib
import shutil
import subprocess
import sys

import attempts
import workspace

# The pinned commits: Mergus as TST-3.5 states it, Menura as TEC-3 states it.
PROJECTS = {
    "mergus": ("https://github.com/eribertocz/mergus", "9989f3944adb52786f3e6400269cd0a18324c770"),
    "menura": ("https://github.com/eribertocz/menura", "1f5b3a1a2206236c17aa5cbde71cf989d674043c"),
}


class FetchError(Exception):
    """A git command that failed, with what git said."""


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


def run_git(directory, url, *arguments):
    """Run git in `directory`; raise `FetchError` with its output when it fails."""
    completed = git(directory, *arguments)
    if completed.returncode != 0:
        said = " ".join(completed.stdout.split())
        raise FetchError(f"git {arguments[0]} failed for {url}: {said}")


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
    download = ("fetch", "--quiet", "--depth", "1", url, commit)
    try:
        run_git(directory, url, "init", "--quiet")
        attempts.attempt(
            lambda: run_git(directory, url, *download),
            lambda error: isinstance(error, FetchError),
        )
        run_git(directory, url, "checkout", "--quiet", "--detach", "FETCH_HEAD")
    except FetchError as error:
        return str(error)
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
