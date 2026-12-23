# Recipe (FLU-14.3)

It grows and is never rewritten whole. One rule per entry.

## Faster work

- Before opening an issue, list every file it will touch under Files, one path per line, including
  `lib.rs` re-exports and test helpers; a missing path costs a red `scope` check and a round trip.
- Give an issue every dependency it needs (including a `Depends on` for work in another open
  pull request), so the session never stops at its start.
- Batch spec-only changes into one pull request; push again on a spec branch only when needed.
- After a merge to main, pull requests lose the dependency cache until main saves it again; a
  `test` job then takes about 20 minutes instead of 4.
- When two pull requests touch the same files, merge one and have the other merge `main` at once.

## Mistakes and how to avoid them

- Never report from memory: run the status script (CI per check at head, merge-tree against main)
  before every message to the maintainer.
- A merge commit must end with the trailer: delete git's `# Conflicts` lines, or `co-author` fails.
- Do not cite a rule ID before the rule exists: `spec-structure` fails.
- A spec change that adds query parameters to `openapi.yaml` fails `openapi` until the routes
  change: pair it with the implementation and say so in both pull requests.
- `gh api` commands containing the word `merge` are denied (even `merged`); read `.state` instead.

- Before saying "ready to tag", the rehearsal must be green on that commit, its `verify` job
  included. `v0.6.0` published nothing because no rehearsal ran the check of the tag (#502).
- A pull request that adds a crate goes stale when the version changes: `Cargo.lock` merges
  without a conflict and every `--locked` build then fails. Try the merged tree before giving it.
- `spec/reference/` is generated: edit the rule file or `scripts/build_index.py`, never the output.
- A published class or message of an error code is never replaced (ERR-1.4): only extended.

## Implementation sessions and the maintainer

- A command denied in a session is lifted only by the maintainer, typing in that session.

- An implementation session's auto-mode check may refuse reading a pull request; give it what it
  needs on main, or in the issue.
- A session that stops with "usage limit" resumes with one message after the reset.
- Archive a session as soon as its pull request merges.
- The maintainer reads Spanish on a phone: short messages, no commands, and every message ends
  with "Listas para fusionar" (green and clean only, in order) and "Faltan".
- Never promise a time for CI machines; say what is running.

## Economy of tokens

- Short messages; for a wake-up with no change, one line plus the two lists.
- Print only what is needed: one line per pull request from the status script.
