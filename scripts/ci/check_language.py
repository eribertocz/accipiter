"""Check `language`: warn about a title, description or commit message that is not English (FLU-10).

It never fails: every finding is a `::warning::` annotation and the job stays green. Text is taken
as Spanish when it has a letter or punctuation mark used in Spanish, or one of a short list of
common Spanish words that are not English words, written in the Latin script.
"""
import re
import sys

import pull_request

SPANISH_CHARACTERS = frozenset(
    "\u00f1\u00d1"  # n with tilde
    "\u00e1\u00e9\u00ed\u00f3\u00fa\u00c1\u00c9\u00cd\u00d3\u00da\u00fc\u00dc"  # accented vowels
    "\u00bf\u00a1"  # inverted question and exclamation marks
)
SPANISH_WORDS = frozenset(
    """
    agregar ahora archivo archivos cambio cambios corregir cuando donde ejemplo entonces esta
    este esto falla gracias hola nueva nuevo para pero porque prueba pruebas que una usuario
    """.split()
)
WORD = re.compile(r"[^\W\d_]+")


def spanish_markers(text):
    """Return the distinct Spanish characters, then the distinct Spanish words, in order."""
    characters = dict.fromkeys(character for character in text if character in SPANISH_CHARACTERS)
    words = dict.fromkeys(
        word.lower() for word in WORD.findall(text) if word.lower() in SPANISH_WORDS
    )
    return list(characters) + list(words)


def findings(texts):
    """Return one message for each `(label, text)` that looks Spanish."""
    found = []
    for label, text in texts:
        markers = spanish_markers(text or "")
        if markers:
            quoted = ", ".join(f"'{marker}'" for marker in markers)
            found.append(f"FLU-10.1: {label} looks Spanish: {quoted}")
    return found


def texts_of(event, commits):
    """Return the title, the description and every commit message, each with its label."""
    pull = event["pull_request"]
    texts = [("the title", pull.get("title")), ("the description", pull.get("body"))]
    texts += [(f"commit {pull_request.short(sha)}", message) for sha, message in commits]
    return texts


def report(event, commits):
    """Print one warning annotation per finding and return 0."""
    for message in findings(texts_of(event, commits)):
        print(f"::warning::{message}")
    return 0


def main():
    """Entry point for the workflow job; an error is a warning, never a failure."""
    try:
        event = pull_request.load_event()
        return report(event, pull_request.commits(*pull_request.event_range(event)))
    except Exception as error:  # Any error: FLU-10 makes this check warn and never fail.
        print(f"::warning::FLU-10: the check could not run: {type(error).__name__}")
        return 0


if __name__ == "__main__":
    sys.exit(main())
