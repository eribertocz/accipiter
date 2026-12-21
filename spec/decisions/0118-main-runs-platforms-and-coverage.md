# 0118 — A push to `main` runs the platforms and coverage; small receipt details

**Decided by:** Maintainer (no check repeated on `main`), 2026-12-21; specification author (rule text, FLU-11.1). **Date:** 2026-12-21. **Status:** accepted.

## Context

Every check of `ci.yml` ran twice: on the head of the pull request and again on `main` after
the merge. The maintainer decided that `main` repeats none of them. #430 showed three rules that
stood in the way: CIN-1.7 (the platforms wait for the Linux checks of the same run), CIN-1.8 (only
`main` writes the dependency cache) and CIN-5.1 (the matrix reads the Linux checks of the tag
commit's run). On 2026-12-21 `platforms (windows-x86-64)` on `main` was cancelled at its
60-minute limit with a cold cache, and a cache saved only on success stays cold.

Three details of the 0.6.0 receipt were decided in the reviews of #420 and #424.

## Decision

- A push to `main` runs `platforms` and `coverage`; the other jobs end as skipped, except that a
  Rust job writes its dependency cache when none exists for its key (CIN-1.13, CIN-1.8). The
  platforms start at once: the Linux checks passed on the pull request's head.
- A cache is written once its build succeeds, even if a later step fails; time limits fit a cold
  build.
- The release workflow runs every check and the platforms on the tag commit, and the matrix is
  built from that run (CIN-4.3, CIN-5.1): checks run twice only once per version.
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
