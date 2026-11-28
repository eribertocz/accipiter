---
name: review-pr
description: Review an implementation pull request against the specification and post the findings as one comment. Use when a pull request is opened or updated, or when asked to review one.
---

# Review a pull request

GitHub GraphQL is not available in cloud sessions: use the REST API through `gh api` only.

1. Read the pull request, its files and its issue: `gh api repos/{owner}/{repo}/pulls/<number>`, `.../pulls/<number>/files`, `.../issues/<issue>`.
2. Read the specification files the issue lists under "Read".
3. Check, and record each finding with file and line (FLU-6.1):
   - **Traceability:** every rule ID of the issue has a passing case or test; no case claims a rule the code does not implement.
   - **Scope:** only the files under "Files" are changed.
   - **Behavior:** nothing the specification does not define; every doubt about observable behavior was raised as an issue.
   - **Security:** identity before anything else; no data without a start record and a signed receipt; values only as bound parameters; nothing sensitive in logs, traces or errors; "not authorized" and "nonexistent" indistinguishable.
   - **Boundaries:** dependency direction (ENG-2); no engine outside the executors, no protocol outside its door; clock and randomness only through `ports`.
   - **Standards:** `spec/engineering/standards.md`; no size exception added; no check weakened.
   - **Determinism:** no unordered iteration into output.
   - **Language:** everything in English.
4. Verify CI: `gh api repos/{owner}/{repo}/commits/<head-sha>/check-runs`.
5. Post one comment with `gh api repos/{owner}/{repo}/issues/<number>/comments -X POST -F body=@<file>`, listing findings by severity: blocking, should fix, note. If there are none, say so.
6. If CI is green and there is no blocking finding, tell the maintainer in a short message that the pull request is ready to merge, with your recommendation (FLU-12.2).
7. Never approve and never merge.
