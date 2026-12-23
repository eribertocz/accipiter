"""Run a container for a check and ask an address of it."""
import contextlib
import sys
import urllib.error
import urllib.request

from commands import ROOT, ReleaseError, output_of

sys.path.append(str(ROOT / "scripts" / "ci"))
import pull_image


def answers(address):
    """Return the status that an address answers, or None while it does not answer."""
    try:
        with urllib.request.urlopen(address, timeout=5) as response:
            return response.status
    except urllib.error.HTTPError as error:
        return error.code
    except OSError:
        return None


def fetch_image(name):
    """Pull an image, tried again when the network fails."""
    try:
        pull_image.pull(name)
    except pull_image.PullError as error:
        raise ReleaseError(str(error)) from error


@contextlib.contextmanager
def running(arguments):
    """Run a container for the time of the block, then remove it with its volumes."""
    container = output_of(["docker", "run", "--detach", *arguments]).strip()
    try:
        yield container
    finally:
        output_of(["docker", "rm", "--force", "--volumes", container])
