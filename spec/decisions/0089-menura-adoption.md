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
