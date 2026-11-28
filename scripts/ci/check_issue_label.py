"""Check `issue-label`: the linked issue carries exactly one of `spec` and `impl` (FLU-5.5).

The label is `impl` for an `issue-` branch and `spec` for a `spec/` branch. The description names
exactly one issue with `Closes #<number>`; a `spec/` pull request that names none passes (CIN-3.5).
"""
import sys

import github_api
import pull_request
from pull_request import BranchKind

SESSION_LABELS = {kind.value for kind in BranchKind}
BRANCH_FORMS = {
    BranchKind.IMPLEMENTATION: "an issue- branch",
    BranchKind.SPECIFICATION: "a spec/ branch",
}


def violations(branch, body, fetch_issue):
    """Return the violations of one pull request; `fetch_issue` returns an issue by number."""
    kind = pull_request.branch_kind(branch)
    if kind is None:
        return [pull_request.branch_violation(branch)]
    issues = pull_request.linked_issues(body)
    linked = pull_request.linked_issue_violation(kind, issues)
    if linked:
        return [linked]
    if not issues:
        return []
    number = issues[0]
    issue = fetch_issue(number)
    labels = sorted({label["name"] for label in issue.get("labels", [])} & SESSION_LABELS)
    if not labels:
        return [f"FLU-5.5: issue #{number} carries neither 'spec' nor 'impl'"]
    if len(labels) > 1:
        return [f"FLU-5.5: issue #{number} carries both 'spec' and 'impl'"]
    if labels[0] != kind.value:
        return [
            f"FLU-5.5: issue #{number} is labeled '{labels[0]}', "
            f"but {BRANCH_FORMS[kind]} needs '{kind.value}'"
        ]
    return []


def main():
    """Entry point for the workflow job."""
    pull = pull_request.load_event()["pull_request"]
    try:
        found = violations(pull["head"]["ref"], pull.get("body"), github_api.fetch_issue)
    except github_api.ApiError as error:
        found = [f"issue-label: {error}"]
    for message in found:
        print(message)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
