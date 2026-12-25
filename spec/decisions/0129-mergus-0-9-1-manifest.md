# 0129 — 0.9.0 reads the manifest contract of Mergus v0.9.1

**Decided by:** Maintainer, by merging the pull request that adds this file, with the recommendation of the specification author. **Date:** 2026-12-25. **Status:** accepted.

## Context

Mergus 0.9 writes manifest contract 1.5.0, which adds the optional member `tables[].fingerprint`.
Accipiter 0.8.0 checks a manifest against the closed schema of 1.4.0, so it adopts no publication
of Mergus 0.9 (SES-6.4). `ornis` needs both in one installation (#536).

The release of v0.9.0 has no files, because its release run failed. v0.9.1 (commit
`18500eee8b6f0ca7aefe2bed6f863f5e76606696`) is the same program with its files.

## Decision

- **ADM-2.8 and TST-3.5** pin Mergus at v0.9.1, schema `VERSION` 1.5.0. 0.9.0 accepts
  `tables[].fingerprint` and ignores it. Manifests of 1.3.0 and 1.4.0 are read as before.
- **The schema stays closed**, for the reason of decision 0123. The proposal of #536, a manifest
  that lists the members a reader must understand, belongs to the contract of Mergus: it is
  studied apart and does not hold 0.9.0.
- **The release sheet** states the manifest contract `>=1.3.0, <=1.5.0`. The range of Mergus,
  `>=0.7.0, <0.10.0`, does not change.

## Consequences

- ADM-2.8, TST-3.5, TST-3.5a and the 0.9.0 rows of RDM-2 and RDM-5 change. No Accipiter contract
  changes.
- An installation takes every replica of Accipiter to 0.9.0 before Mergus to 0.9.1: a replica of
  0.8.0 goes on serving the last publication it could read.
