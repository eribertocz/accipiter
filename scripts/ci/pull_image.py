"""Pull container images before a job runs them, trying again when the network fails.

Usage: pull_image.py <image pinned by digest> [<image> ...]

`docker run` pulls a missing image itself, but gives up at the first failure to reach the registry.
Docker checks the digest of what it pulls.
"""
import subprocess
import sys

import attempts


class PullError(Exception):
    """An image that Docker could not pull, with what Docker said."""


def pull(image, run=subprocess.run):
    """Pull one image; raise `PullError` with the output of Docker when every try fails."""
    def once():
        completed = run(["docker", "pull", "--quiet", image], stdout=subprocess.PIPE,
                        stderr=subprocess.STDOUT, text=True, check=False)
        if completed.returncode != 0:
            raise PullError(f"docker pull failed for {image}: {completed.stdout.strip()}")

    attempts.attempt(once, lambda error: isinstance(error, PullError))


def main(arguments):
    """Entry point: print one line and the problem; return 1 if an image cannot be pulled."""
    if not arguments:
        print("usage: pull_image.py <image> [<image> ...]", file=sys.stderr)
        return 2
    try:
        for image in arguments:
            pull(image)
    except PullError as error:
        print(f"FAIL pull-image\n{error}")
        return 1
    print("ok pull-image")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
