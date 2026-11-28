"""Check `scope`: the branch name against the files changed (FLU-3.3, FLU-5.3, CIN-3.5, CIN-3.6).

- The branch is `issue-<number>-<short-name>` or `spec/<topic>`.
- A `spec/` branch changes only paths of `.github/specification-scope.txt`; an `issue-` branch
  changes none of them.
- The description names exactly one issue with `Closes #<number>`; a `spec/` pull request may
  name none.
- An `issue-` branch changes only paths that its issue lists under `## Files`.
"""
import sys

import github_api
import pull_request
from pull_request import BranchKind


def violations(branch, body, changed, scope, fetch_issue):
    """Return the violations of one pull request; `fetch_issue` returns an issue by number."""
    kind = pull_request.branch_kind(branch)
    if kind is None:
        return [pull_request.branch_violation(branch)]
    issues = pull_request.linked_issues(body)
    linked = pull_request.linked_issue_violation(kind, issues)
    found = [linked] if linked else []
    if kind is BranchKind.SPECIFICATION:
        found += [
            f"FLU-5.3: {path} is outside the specification scope; a spec/ branch may not change it"
            for path in changed
            if not pull_request.covered(path, scope)
        ]
        return found
    found += [
        f"FLU-5.3: {path} is in the specification scope; an issue- branch may not change it"
        for path in changed
        if pull_request.covered(path, scope)
    ]
    if linked is None:
        number = issues[0]
        files = pull_request.issue_files(fetch_issue(number).get("body"))
        found += [
            f"CIN-3.6: {path} is not listed under Files of issue #{number}"
            for path in changed
            if not pull_request.covered(path, files)
        ]
    return found


def main():
    """Entry point for the workflow job."""
    event = pull_request.load_event()
    pull = event["pull_request"]
    base, head = pull_request.event_range(event)
    try:
        found = violations(
            pull["head"]["ref"],
            pull.get("body"),
            pull_request.changed_paths(base, head),
            pull_request.read_scope(),
            github_api.fetch_issue,
        )
    except github_api.ApiError as error:
        found = [f"scope: {error}"]
    for message in found:
        print(message)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
