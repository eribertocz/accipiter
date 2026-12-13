# 0104 — The consistency suite of 0.4.0

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-13. **Status:** accepted.

## Context

The consistency gate of 0.4.0 (RDM-3) said only "publications during sessions and a defective
publication" (TST-2.8). No test could be named as the gate, so it could neither pass nor fail.
The session tests of issue 227 cover one replica with components wired by hand and a local
durable place, not the shared stores and the periodic read of the pointer.

## Decision

- **TST-2.8a** names the gate: six cases in the "Test cases" table of `testing.md` (15 to 20).
  They cover a ticket after a later adoption, the same ticket on a second replica, requests
  while the pointer moves, a publication that fails its contract, a publication that breaks
  the active model, and a restart.
- **Real stores.** The cases run against the object storage of TST-3.6 for both the Mergus
  catalog and the durable place, because the adoption list (SES-6.6) and the ticket lookup
  across replicas live there. The pointer is read through each replica's injected clock, so the
  tests are deterministic and need no waiting.
- **A marker in every row.** Each publication's data names its publication in every row, so a
  mix of publications in one answer (SES-6.5) is visible.
- **Withdrawn publications** stay out until 0.7.0 (SES-6.8).

## Consequences

Rule TST-2.8a is new and exempt from coverage, like the other rules about tests. No contract
changes.
