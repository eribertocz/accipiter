# 0083 — Menura runtime codes and the record of a rejected request

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-06. **Status:** accepted.

## Context

Implementing #162 showed two gaps:

- EXD-6.5 delivers a Menura code recognized by its prefix in an engine error, but ERR-1.3 gives a
  class and a message only to compilation codes and to `REXE-01` to `REXE-04`.
- AUD-2.2 records a rejected request with the `purpose` of the function the door received, but
  authentication runs before the core knows the function, and the closed list of AUD-2.1a has no
  purpose for an administration route.

## Decision

- Every Menura code raised while the query runs, other than `REXE-01` to `REXE-04`, is delivered
  with `source = "menura"`, class `invalid_query` and the one fixed message "The query failed while
  it ran in the data store." (ERR-1.3). The engine's own message stays in the technical log
  (EXD-6.6).
- The door gives the purpose of the route to the core with the request, before authentication, so
  a rejection at any stage carries it (AUD-2.2).
- A request to an administration route, rejected at any stage, is one `admin` record with
  `outcome.status = "error"` and its exact code, not a `request` record (AUD-2.1, AUD-2.2).

## Consequences

No code changes meaning. The administration API records its own rejections; the query path
records only `request` records.
