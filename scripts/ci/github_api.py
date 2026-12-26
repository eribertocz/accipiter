"""The only access of the checks to the GitHub API: one call that reads and one that opens an issue.

The workflow gives the automatic `GITHUB_TOKEN` with read permissions only (CIN-3.4), except the
job of a scheduled check that opens the issues of its findings (CIN-2). The token is sent in a
header and never printed, not even in an error.
"""
import json
import os
import urllib.error
import urllib.request

import attempts

TIMEOUT_SECONDS = 30


class ApiError(Exception):
    """A GitHub API call that did not return a JSON document."""


def request_to(path, document=None):
    """Return the request to `repos/<repository>/<path>`, which sends `document` when given."""
    base = os.environ.get("GITHUB_API_URL", "https://api.github.com")
    repository = os.environ.get("GITHUB_REPOSITORY", "")
    return urllib.request.Request(
        f"{base}/repos/{repository}/{path}",
        data=None if document is None else json.dumps(document).encode("utf-8"),
        headers={
            "Accept": "application/vnd.github+json",
            "Authorization": f"Bearer {os.environ.get('GITHUB_TOKEN', '')}",
            "X-GitHub-Api-Version": "2022-11-28",
        },
    )


def answer_to(path, call):
    """Return what `call` returns; a failure is an `ApiError` that names only `path`."""
    try:
        return call()
    except urllib.error.HTTPError as error:
        raise ApiError(f"GitHub API returned {error.code} for {path}") from None
    except (urllib.error.URLError, TimeoutError, ValueError) as error:
        raise ApiError(f"GitHub API call for {path} failed: {type(error).__name__}") from None


def fetch_json(path):
    """Return the JSON document at `repos/<repository>/<path>` of the GitHub REST API."""

    def once():
        with urllib.request.urlopen(request_to(path), timeout=TIMEOUT_SECONDS) as response:
            return json.load(response)

    return answer_to(path, lambda: attempts.attempt(once))


def create_issue(title, body, labels):
    """Open an issue. It is never tried again: a lost answer could open it twice."""
    request = request_to("issues", {"title": title, "body": body, "labels": list(labels)})

    def once():
        with urllib.request.urlopen(request, timeout=TIMEOUT_SECONDS) as response:
            return json.load(response)

    return answer_to("issues", once)


def fetch_issue(number):
    """Return the issue with this number."""
    return fetch_json(f"issues/{number}")
