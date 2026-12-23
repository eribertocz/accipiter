"""Try a download again when the network fails: at most three times, with a growing pause.

Only downloads are tried again, never a test (CIN-3.3). What a download brings is verified by its
caller as before, against its pinned commit or digest.
"""
import http.client
import time
import urllib.error

# The pauses, in seconds, before the second and the third try.
PAUSES = (2, 10)
TOO_MANY_REQUESTS = 429
SERVER_ERROR = 500


def network_failed(error):
    """Return whether a failed HTTP download may work if it is tried again."""
    if isinstance(error, urllib.error.HTTPError):
        return error.code == TOO_MANY_REQUESTS or error.code >= SERVER_ERROR
    return isinstance(error, (OSError, http.client.HTTPException))


def attempt(download, again=network_failed):
    """Return what `download` returns; try it again while it raises an error that `again` accepts.

    The last error is raised as it is.
    """
    for pause in PAUSES:
        try:
            return download()
        except Exception as error:
            if not again(error):
                raise
        time.sleep(pause)
    return download()
