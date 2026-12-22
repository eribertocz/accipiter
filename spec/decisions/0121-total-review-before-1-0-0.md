# 0121 — A version that reviews the whole product before 1.0.0

**Decided by:** Maintainer, 2026-12-22. **Status:** accepted.

## Context

The maintainer asks for a version before 1.0.0 that reviews everything, area by area, and takes
Accipiter to the highest level: lineage, quality, security, scalability, maintainability, speed
and an unbreakable data store. The plan had the hardening of 0.15.0 and one engineering review
(RDM-3.3), but no place for the rest nor for the fixes the review would ask for.

## Decision

- 0.16.0, after 0.15.0 and before 1.0.0, is that version (RDM-3.4). It comes last so that it
  reviews every function once, already built. The estimate of 1.0.0 moves five days.
- It has seven phases, one per area. A phase closes only with its findings closed.
- Three functions are candidates, not commitments; the plan of the version that takes one names
  it: an explanation of a number in plain language with its origin; a warning when data is stale
  or looks unusual; and which consumers a change affects. 0.7.0 already brings freshness and
  `explain`, so each is compared with what exists first.
- Screens belong to the applications that use Accipiter, and the data store to Mergus. Accipiter
  reviews what it gives to the first and what it reads from the second.

## Rejected

- Reviewing now, during 0.6.0: it would delay the delivery to `ornis`, and most functions do not
  exist yet.
- Only widening 0.15.0: measuring and fixing everything does not fit in one version (RDM-8.12).

## Rules

RDM-2, RDM-3.4.
