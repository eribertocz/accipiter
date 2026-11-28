"""Check `co-author`: every commit of the pull request carries the trailer naming the AI (FLU-5.4).

The trailer is a line `Co-Authored-By: Claude …` in the last paragraph of the commit message,
which is where git keeps trailers. The key is compared without regard to case, as git does.
"""
import re
import sys

import pull_request

TRAILER = re.compile(r"^co-authored-by:\s*Claude\b", re.IGNORECASE)


def has_trailer(message):
    """Whether the last paragraph of the message has the `Co-Authored-By: Claude` trailer."""
    paragraphs = [part for part in re.split(r"\n\s*\n", message.strip()) if part.strip()]
    if len(paragraphs) < 2:
        return False
    return any(TRAILER.match(line.strip()) for line in paragraphs[-1].splitlines())


def violations(commits):
    """Return one message for each `(sha, message)` commit without the trailer."""
    return [
        f"FLU-5.4: commit {pull_request.short(sha)} has no 'Co-Authored-By: Claude' trailer"
        for sha, message in commits
        if not has_trailer(message)
    ]


def main():
    """Entry point for the workflow job."""
    base, head = pull_request.event_range(pull_request.load_event())
    found = violations(pull_request.commits(base, head))
    for message in found:
        print(message)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
