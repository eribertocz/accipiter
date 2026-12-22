# 0118 — A push to `main` runs every check at once; small receipt details

**Decided by:** Maintainer (`main` runs every check at once), 2026-12-21; specification author (rule text, FLU-11.1). **Date:** 2026-12-21. **Status:** accepted.

## Context

On `main`, the `platforms` jobs waited for the Linux checks of the same run, so a run of `main`
took the Linux time plus the platforms time. The maintainer first decided that `main` repeats no
Linux check, then, the same day, that it repeats them all at once: two pull requests that each
passed alone can fail together, and finding that only at the tag costs a fix and a new tag. #430 showed three rules that
stood in the way: CIN-1.7 (the platforms wait for the Linux checks of the same run), CIN-1.8 (only
`main` writes the dependency cache) and CIN-5.1 (the matrix reads the Linux checks of the tag
commit's run). On 2026-12-21 `platforms (windows-x86-64)` on `main` was cancelled at its
60-minute limit with a cold cache, and a cache saved only on success stays cold.

Three details of the 0.6.0 receipt were decided in the reviews of #420 and #424.

## Decision

- A push to `main` runs every check, the platforms and `coverage`, all at once (CIN-1.13). The
  platforms do not wait for the Linux checks, which passed on the pull request's head; the Linux
  checks run beside the longer platforms, so `main` takes no longer.
- A cache is written once its build succeeds, even if a later step fails; time limits fit a cold
  build.
- The release workflow runs every check and the platforms on the tag commit, and the matrix is
  built from that run (CIN-4.3, CIN-5.1).
- A request that no longer compiles during regeneration: the recorded producer gives
  `ACC_RCP_REGENERATION_MISMATCH` and the alarm; another gives `ACC_RCP_REGENERATION_UNAVAILABLE`
  (RCP-5.2a).
- `accipiter receipt verify` refuses a result file with more than 8 128-bit integer columns
  (RCP-6.3a).
- The `asked.filter` of a receipt's `audit_read` record is the request identifier, or the two
  identifiers of Compare (RCP-6.6).
- No pull request of the next version merges before the current version's tag (RDM-8.4).

## Rules

CIN-1.5, CIN-1.6, CIN-1.7, CIN-1.8, CIN-1.13, CIN-4.3, CIN-5.1, RCP-5.2a, RCP-6.3a, RCP-6.6, RDM-8.4.
