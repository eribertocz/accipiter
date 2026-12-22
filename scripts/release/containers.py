"""Run a container for a check and ask an address of it."""
import contextlib
import urllib.error
import urllib.request

from commands import output_of


def answers(address):
    """Return the status that an address answers, or None while it does not answer."""
    try:
        with urllib.request.urlopen(address, timeout=5) as response:
            return response.status
    except urllib.error.HTTPError as error:
        return error.code
    except OSError:
        return None


@contextlib.contextmanager
def running(arguments):
    """Run a container for the time of the block, then remove it with its volumes."""
    container = output_of(["docker", "run", "--detach", *arguments]).strip()
    try:
        yield container
    finally:
        output_of(["docker", "rm", "--force", "--volumes", container])
