---
name: implement-issue
description: Implement one GitHub issue of this repository end to end, from reading the issue to opening the pull request. Use when asked to implement, work on or fix an issue.
---

# Implement an issue

GitHub GraphQL is not available in cloud sessions: use the REST API through `gh api` only.
Do not narrate in the chat (AGENTS.md section 3).

1. Read the issue with `gh api repos/{owner}/{repo}/issues/<number>`. Confirm it has the label `impl` and every section of the template: version and file, rule IDs, "Read", acceptance criteria, out of scope, dependencies and "Files". If any is missing, comment on the issue naming what is missing, and stop.
2. Check that every issue under "Depends on" is closed. If not, comment which one is open, and stop.
3. Read `spec/02-principles.md` and only the files under "Read". If they are not enough to implement without guessing observable behavior, open a `spec-defect` issue, link it in the issue, and stop.
4. Create the branch: `git switch -c issue-<number>-<short-name>` from an up-to-date `main`.
5. For each rule ID, write its conformance cases or tests first (skill `add-conformance-case`), run them, and confirm they fail.
6. Implement the smallest code that makes them pass, following `AGENTS.md` sections 4 to 6.
7. Run `just check` and the conformance cases of the issue (`just conformance <id>`).
8. Review your own diff: only files under "Files", no commented-out code, no `unwrap`, every public item documented, size limits met.
9. Commit with Conventional Commits and the issue number, each commit with the `Co-Authored-By` trailer. Push the branch. To bring `main` in, merge it (with the trailer); never rebase, amend or force-push a pushed branch.
10. Open the pull request with `gh api repos/{owner}/{repo}/pulls -X POST -f title=... -f head=<branch> -f base=main -F body=@<file>`, filling every section of the template. Add the label `impl` with `gh api repos/{owner}/{repo}/issues/<pr>/labels -X POST -f "labels[]=impl"`.
11. When review arrives, answer each finding with a new commit and a reply of one or two lines.
12. End with one message of at most five lines. Do not merge.
