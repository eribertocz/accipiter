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

- Before a pull request opens, check the trailer of every commit since `main`, merge commits
  included. If one lacks it, open it from a new branch: `git switch -c <new> origin/main`,
  `git merge --squash <old>`, one commit, empty diff with the old branch.
- In "Files" of an issue, one path per line at the start of its bullet: `scope` reads only the first.
- A pull request does not run the Windows and macOS tests; `main` does. Read the `platforms` jobs of
  each merge at once: 0.7.0 found on its last day a test that had failed since the merge before.
- A test that reads the files of a running replica uses `stored_files` of `tests/common`: Windows
  refuses to read a locked file.
- Read #348 whole before the last pull request of a version, not only before its tag.
- A new specification gets one independent review by a reader who receives only the rules and the
  code. For the lanes it found fourteen real gaps in three minutes.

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

- When a version is planned, and again before its last pull request, read the last release of each
  neighbor and apply RDM-5.3: Menura 1.7.0 came out the day 0.8.0 was being finished, and it was
  noticed only when it was ready to tag.
- The last pull request of a version also moves the upgrade test to the previous release:
  `scripts/ci/fetch_previous_release.py`, `ci.yml` and `justfile` go under its Files.
- `check_rule_coverage.py --release` proves something only once the version of the workspace is the
  new one.
- The schema of a served contract may run ahead of its code only when the contract is in
  `contracts-ahead.json`, which is code: list it in an implementation issue first.
- Before calling two issues parallel, follow each trait and each shared struct to its test doubles and
  its wiring in `serve/`: #513 and #514 "shared no file" on paper and needed five of the same.
- Before the tag, three independent read-only reviews go over everything since the last release: the
  code, what is stored and read by the previous version, and the guide with the notes. For 0.9.0 they
  found what no pull request review had seen.
- Never merge the specification of the next version before the tag of the current one (RDM-8.4).
- A finding of a review that needs code is not closed by a specification pull request: it needs its
  issue, and both are merged before the tag.
- `load` and `chaos` start hours after their scheduled time, and block a release while they run on its
  commit: the maintainer starts them by hand before the tag, and tags before the next schedule.
- Run `cargo clippy --all-targets` for Windows in the session: no pull request compiles for Windows.
- Rebuild `accipiter-worker` before running the tests of the program: an old one fails for no reason.
- A lane test that fails with `ACC_AUD_UNAVAILABLE` on a CI machine is a slow disk (#554, point 9).
- Give the maintainer one link to the new release with the tag, the commit, the title, the notes and
  "pre-release" already filled in.
- A finding of security is written in public only after the release that corrects it.
- After each merge, read the jobs `platforms` of `main` before offering the next pull request: Windows and
  macOS run only there. An unused import on Windows stayed red for hours because nobody looked.
- No check of a pull request builds `fuzz/`: the nightly run was the first to say that it did not compile
  (until #600).
- The check of the tag fails if anything is unfinished on that commit, a scheduled run too (until #600).
  Observed hours, UTC: `fuzz` 12:45 to 13:55, `chaos` 14:00 to 14:50, `advisories` and `upstream-watch`
  15:30 to 15:50. Ask for `load`, `chaos` and the rehearsal of the delivery in one visit, and give the link
  of the release only when all three ended.
- A job of `main` that failed because a download did not answer, before any test ran, is run again once; any
  other failure is a defect.
- A published code never leaves the registry (ERR-1.4): a test of `accipiter-contracts` fails.
- Before a specification pull request, also run the tests of `accipiter-contracts`, `accipiter-http`,
  `accipiter-conformance` and `accipiter-door-api`: they read the registry, the messages and the API description.
- The check `co-author` reads merge commits too: merge `main` with `-m` twice, the second one the trailer.
