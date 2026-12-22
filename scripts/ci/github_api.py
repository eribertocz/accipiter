"""The only access of the guards to the GitHub API: one read-only REST call.

The workflow gives the automatic `GITHUB_TOKEN` with read permissions only (CIN-3.4). The token
is sent in a header and never printed, not even in an error.
"""
import json
import os
import urllib.error
import urllib.request

import attempts

TIMEOUT_SECONDS = 30


class ApiError(Exception):
    """A GitHub API call that did not return a JSON document."""


def fetch_json(path):
    """Return the JSON document at `repos/<repository>/<path>` of the GitHub REST API."""
    base = os.environ.get("GITHUB_API_URL", "https://api.github.com")
    repository = os.environ.get("GITHUB_REPOSITORY", "")
    request = urllib.request.Request(
        f"{base}/repos/{repository}/{path}",
        headers={
            "Accept": "application/vnd.github+json",
            "Authorization": f"Bearer {os.environ.get('GITHUB_TOKEN', '')}",
            "X-GitHub-Api-Version": "2022-11-28",
        },
    )

    def once():
        with urllib.request.urlopen(request, timeout=TIMEOUT_SECONDS) as response:
            return json.load(response)

    try:
        return attempts.attempt(once)
    except urllib.error.HTTPError as error:
        raise ApiError(f"GitHub API returned {error.code} for {path}") from None
    except (urllib.error.URLError, TimeoutError, ValueError) as error:
        raise ApiError(f"GitHub API call for {path} failed: {type(error).__name__}") from None


def fetch_issue(number):
    """Return the issue with this number."""
    return fetch_json(f"issues/{number}")
