# 0089 — Which Accipiter version adopts each Menura release

**Decided by:** Maintainer, on the recommendation of the specification author (FLU-11.3). **Date:** 2026-12-07. **Status:** accepted.

## Context

Ceyx asked when the query capabilities Menura plans (windows, ranking, top N, and later items)
reach clients through Accipiter (#182, R-6). RDM-5.2 only required each version to declare the
Menura versions it supports, so no client could plan.

## Decision

Each Menura minor version is supported from the first Accipiter minor version released after it
is published, as a dependency update (RDM-5.3).

## Consequences

A client can predict when a Menura capability is available. Each Accipiter version gains a
dependency-update issue whenever a Menura minor version was published since the previous one.

**Note, 2026-12-25 (maintainer, on the recommendation of the specification author).** 0.8.0 is
released with Menura 1.6.2, although 1.7.0 was published on 2026-12-24: 0.8.0 was already built and
proved whole with 1.6.2. 0.9.0 adopts 1.7.0. The rule itself does not change.
