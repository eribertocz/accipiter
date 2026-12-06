# 0087 — Filters, stage times and checks in the records of 0.3.0, and least permission

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-06. **Status:** accepted.

## Context

Issue #178, raised while implementing #175, found three points that could not be implemented
without guessing: where the filter member names of AUD-3.1 come from, since the filter of a
request is an expression that Menura's plan does not break into members; the keys and bounds of
`timings_ms`; and how OPS-2.2 is tested when the object store of TST-3 runs with one account.
A fourth point, what "passes its checks" means for an administration record (AUD-3.5), was
pending from #172.

## Decision

- In the profile of 0.3.0, `asked.filters` is absent. Reading member names out of the
  expression would interpret the question (PRI-5); names and values enter together with AUD-4.
- `timings_ms` lives only in the end record of a request, with one key per stage of REC-4 from
  1 to 8 that started, named `receive`, `identify`, `limit`, `pin`, `compile`, `cache`,
  `execute`, `receipt`, in whole milliseconds by the monotonic clock. Stages 9 and 10 cannot be
  timed inside the record they write.
- An administration action passes its checks when it passes stages 1 and 2; a registry decision
  is the outcome of an applied action.
- For OPS-2.2 in 0.3.0, Accipiter's part is tested: only reads and conditional writes are sent,
  and the store rejects a second write at a key. The restricted-credential test on TST-3 enters
  with the expiry process, which is when two credentials first exist.

## Consequences

Every field of a 0.3.0 record is defined. The CI workflow does not change in 0.3.0.
