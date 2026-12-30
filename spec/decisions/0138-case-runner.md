# 0138 — The case runner enters in 0.11.0

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-29. **Status:** accepted.

## Context

CFS-4.8 (decision 0114) said that the runner of the conformance suite and its first cases enter in
0.6.0. The review before 0.10.0 ([`2026-12-29-before-0.10.0.md`](../reviews/2026-12-29-before-0.10.0.md))
found that no issue of 0.6.0 carried it: `accipiter-conformance` reads and checks the case format, and
a case that is due always fails, because nothing runs it. `conformance/` holds no case, so
`just conformance` passes without running one. No check noticed it, because a test named after a rule
covers the rule as well (CFS-4.2), and every rule of the released versions has one.

## Decision

- The runner and the first cases enter in 0.11.0, as one issue, planned with that version. It runs the
  release binary from outside.
- From 0.11.0, each rule of a version that the case format can express has a case. The cases of the
  rules of 0.2.0 to 0.10.0 are written by 0.15.0, as before.
- Until then the parity of 0.10.0 (TST-2.6) is a test of the repository.
- It does not enter 0.10.0: it proves again, from outside, what named tests already prove, and no
  function of the product waits for it.

## Consequences

CFS-4.8 and the roadmap change. No released behavior does.
