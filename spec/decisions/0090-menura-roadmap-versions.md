# 0090 — Menura versions cited by Accipiter follow Menura's current roadmap

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-07. **Status:** accepted.

## Context

Ceyx pointed out (#182, F-1 and F-2) that Menura's roadmap at commit `4efcaea` moved window
metrics, ranking and top N, the element `id` extension and the `business` extension from Menura
1.3.0 to 1.4.0, and query parameters to 1.6.0. Accipiter still cited the earlier versions.

## Decision

DIS-2.7, DIS-10.1, RCP-2.6 and the tables of `roadmap.md` cite Menura 1.4.0 for `id` and
`business`, and Menura 1.6.0 for query parameters. No rule changes meaning: each feature still
activates when Accipiter supports the Menura version that brings it (RDM-5.3).

## Consequences

The citations match Menura's roadmap of 2026-12-02.
