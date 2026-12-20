# 0115 — Discover before the cache: 0.7.0 and 0.8.0 swap

**Decided by:** Maintainer, on the recommendation of the specification author (scope decision, FLU-11.2). **Date:** 2026-12-20. **Status:** accepted.

## Context

Ceyx 0.5.0, its first figure with the Accipiter client, waits for Discover (board row DEP-9 of
`eribertocz/ornis#28`, `eribertocz/ceyx#614`). Discover was planned as 0.8.0, after the cache
(0.7.0). Discover needs nothing unpublished: Menura 1.2.0 for `describe` and `dependencies`. The
cache needs the withdrawn-publication marker of Mergus (MG-REQ-0256), released in Mergus v0.7.0 on
2026-12-13. No module waits for the cache. Discover works without it: DIS-2.5 only allows keeping the
catalog in memory, and RDM-4.3 delivers a function in its minimal form without a later version.

## Decision

Discover is 0.7.0 and the cache is 0.8.0. The coverage scopes of the two versions swap whole; the
withdrawn-publication case of the consistency gate (TST-2.8, SES-6.8) moves with the cache to 0.8.0;
the units of receipt columns (RCP-2.6) arrive with Discover, now 0.7.0.

## Consequences

Ceyx gets Discover one version earlier, with no dependency on any other module. The cache waits one
version more, which delays no one. The version constants of the routes in the code follow the
roadmap in an implementation issue of 0.7.0. 0.5.0 and its date do not change.
