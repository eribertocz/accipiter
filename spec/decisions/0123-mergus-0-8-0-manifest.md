# 0123 — 0.6.0 reads the manifest contract of Mergus v0.8.0

**Decided by:** Maintainer, with the recommendation of the specification author. **Date:** 2026-12-22. **Status:** accepted.

## Context

Mergus released v0.8.0 (commit `9989f3944adb52786f3e6400269cd0a18324c770`) on 2026-12-22, after the
plan of 0.6.0 was approved. Its manifest contract 1.4.0 adds two optional members,
`base_manifest_id` and `source_commit`. Accipiter checks a manifest against a closed schema, so
0.6.0 at contract 1.3.0 would reject every manifest that carries one of them, and it would keep
serving the previous publication or none (SES-6.4). `source_commit` is present whenever the
project is a clean Git work tree, the usual case.

v0.8.0 has no release binaries. Mergus publishes them with 0.9.0, planned for 2026-12-26, whose
`main` writes the same contract 1.4.0 today; `ornis` 0.3.0 would install it with Accipiter 0.6.0.

## Decision

- **ADM-2.8 and TST-3.5** pin Mergus at v0.8.0, schema `VERSION` 1.4.0. 0.6.0 accepts both new
  members and ignores them. Manifests of contract 1.3.0 are read as before.
- **The schema stays closed.** A member that Accipiter does not know could change what the data
  means, as a withdrawal or a personal-data mark does. An unknown member stops the adoption and
  raises an alarm; it is never ignored in silence.
- **The release sheet** states Mergus `>=0.7.0, <0.10.0` and the manifest contract
  `>=1.3.0, <=1.4.0`. Before the tag, the specification author checks that Mergus 0.9.0, or its
  `main` if it is not released, still writes contract 1.4.0; if not, the range ends at `<0.9.0` and
  #348 is told (CIN-4.10).

## Consequences

ADM-2.8, TST-3.5 and the 0.6.0 row of RDM-5 change. No Accipiter contract changes.
