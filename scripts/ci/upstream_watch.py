"""Find the tags of the neighbors that no issue names yet (CIN-2.5).

Usage: upstream_watch.py <report>

The neighbors are those of RDM-5.4: Menura, Mergus and `ornis`. A tag is new when it is not one of
`READ_BEFORE`, the tags that existed when this watch was written, and no issue of this repository,
open or closed, names it: its text holds the neighbor and the tag side by side, as in `Mergus
v0.9.1` or `v0.9.1 of Mergus`. In a title, the version without its `v` is enough (`Mergus 0.9.1`); in
a body it is not, because a plan names a version before it is published. The tag alone names
nothing, because Accipiter has versions of the same numbers. The new tags go to `<report>`, in the form that `open_findings.py` reads.
"""
import json
import pathlib
import re
import subprocess
import sys

import attempts
import github_api

OWNER = "https://github.com/eribertocz"
READ_BEFORE = {
    "Menura": (
        "v0.1.0 v0.2.0 v0.3.0 v0.4.0 v0.5.0 v0.6.0 v0.7.0 v0.8.0 v0.9.0 v1.0.0 v1.1.0 v1.1.1 "
        "v1.2.0 v1.2.1 v1.2.2 v1.3.0 v1.4.0 v1.5.0 v1.6.0 v1.6.1 v1.6.2 v1.7.0 v1.8.0"
    ).split(),
    "Mergus": "v0.1.0 v0.2.0 v0.3.0 v0.4.0 v0.5.0 v0.6.0 v0.7.0 v0.8.0 v0.9.0 v0.9.1".split(),
    "ornis": "v0.1.0 v0.1.1 v0.2.0 v0.2.1 v0.2.2 v0.2.3".split(),
}
TAG = re.compile(r"\trefs/tags/(?P<tag>[^\s^]+)$", re.MULTILINE)
ISSUES_OF_A_PAGE = 100


class WatchError(Exception):
    """The tags of a neighbor cannot be read."""


def read_tags(neighbor, run=subprocess.run):
    """Return the tags of a neighbor, in the order that git lists them."""

    def once():
        completed = run(["git", "ls-remote", "--tags", f"{OWNER}/{neighbor.lower()}"],
                        stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, check=False)
        if completed.returncode != 0:
            raise WatchError(f"cannot read the tags of {neighbor}")
        return completed.stdout

    listed = attempts.attempt(once, lambda error: isinstance(error, WatchError))
    return list(dict.fromkeys(match.group("tag") for match in TAG.finditer(listed)))


def issue_texts(fetch_json=github_api.fetch_json):
    """Return the title and the body of every issue, open or closed; a pull request is none."""
    texts, page = [], 1
    while True:
        issues = fetch_json(f"issues?state=all&per_page={ISSUES_OF_A_PAGE}&page={page}")
        texts += [f"{issue['title']}\n{issue.get('body') or ''}" for issue in issues
                  if "pull_request" not in issue]
        if len(issues) < ISSUES_OF_A_PAGE:
            return texts
        page += 1


def is_named(neighbor, tag, texts):
    """Return whether one of `texts` names the tag of the neighbor."""
    name, end = re.escape(neighbor), r"(?![\w-]|\.\w)"
    exact, version = rf"(?<![\w.]){re.escape(tag)}{end}", re.escape(tag.removeprefix("v")) + end
    beside = rf"\b{name}\b[\s`'\"(:/@]*"
    anywhere = re.compile(rf"{beside}{exact}|{exact}[`'\"]* of [`'\"]*{name}\b", re.IGNORECASE)
    in_title = re.compile(beside + version, re.IGNORECASE)
    return any(anywhere.search(text) or in_title.search(text.split("\n", 1)[0]) for text in texts)


def new_tags(tags, texts):
    """Return a finding for each tag of `{neighbor: tags}` that is new."""
    return [
        {"finding": f"{neighbor} {tag}",
         "detail": f"{OWNER}/{neighbor.lower()}/releases/tag/{tag}"}
        for neighbor, published in tags.items()
        for tag in published
        if tag not in READ_BEFORE[neighbor] and not is_named(neighbor, tag, texts)
    ]


def main(arguments, tags_of=read_tags, fetch_json=github_api.fetch_json):
    """Entry point: write the new tags and return 1 if there is any."""
    if len(arguments) != 1:
        print("usage: upstream_watch.py <report>")
        return 2
    report = pathlib.Path(arguments[0])
    report.unlink(missing_ok=True)
    try:
        findings = new_tags({name: tags_of(name) for name in READ_BEFORE}, issue_texts(fetch_json))
    except (WatchError, github_api.ApiError) as error:
        print(error)
        return 1
    if not findings:
        return 0
    report.parent.mkdir(parents=True, exist_ok=True)
    report.write_text(json.dumps({"findings": findings}), encoding="utf-8")
    print("\n".join(finding["finding"] for finding in findings))
    return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
