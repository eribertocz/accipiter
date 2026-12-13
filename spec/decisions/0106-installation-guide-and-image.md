# 0106 — Installation guide in 0.4.0, container image in 0.5.0

**Decided by:** Maintainer (scope, FLU-11.3), on the recommendation of the specification author, after a proposal of the Ceyx specification author. **Date:** 2026-12-13. **Status:** accepted.

## Context

Accipiter publishes signed binaries, checksums, a bill of materials, provenance and
`docs/verify-a-release.md`. Nothing explains how to install and run it, and there is no
container image. Ceyx ships as one executable and a signed container image, and needs Accipiter
reachable beside it.

## Decision

- **CIN-4.6, from 0.4.0:** `docs/installation.md` covers download and verification, the
  smallest configuration, start, health, upgrade and removal, and states for clients the base
  address, the compatibility of `/v1` and the contract policy before 1.0.0. It only documents
  rules that exist, so it fits before the freeze of 0.4.0.
- **CIN-4.7, from 0.5.0:** an official container image per release, built from the release
  binaries, unprivileged, with a read-only root file system, signed, with its bill of materials
  and provenance. It is a new release artifact that needs its own workflow and tests. Adding it
  now would put the date of 0.4.0 at risk, and it blocks no production use (RDM-8.9).

## Consequences

CIN-4.6 and CIN-4.7 are new and exempt from coverage, like the other release rules.
