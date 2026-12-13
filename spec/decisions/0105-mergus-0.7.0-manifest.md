# 0105 — 0.4.0 reads the manifest contract of Mergus v0.7.0

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-13. **Status:** accepted.

## Context

0.4.0 reads DuckLake catalogs with a `data_path` (EXD-4.5) and SQLite metadata catalogs (decision
0103). Mergus writes `catalogs[].data_path` from manifest contract 1.3.0, its release v0.7.0.
Accipiter still validated manifests against contract 1.0.0, which is a closed schema: a real
manifest of Mergus v0.7.0, with `data_path`, `definition` or `pii`, would be rejected at
adoption (SES-6.2, SES-6.4).

Mergus has fixed the commit of v0.7.0 (`c0279481571c0c95d87bc5159cd49ab878b48c78`). The tag
waits for the end of a 24-hour test campaign, and will be placed on that commit.

## Decision

- **ADM-2.8 and TST-3.5** pin Mergus at `c0279481571c0c95d87bc5159cd49ab878b48c78`, schema
  `VERSION` 1.3.0. The pin is by commit, as TST-3.5 has always pinned it, so the missing tag
  does not hold 0.4.0 back.
- **New optional members.** 0.4.0 accepts `catalogs[].data_path`, `tables[].definition` and
  `tables[].pii`. It uses `data_path` (EXD-4.5) and ignores the other two; personal-data labels
  enter with 0.5.0 (RDM-5).
- **If the tag lands elsewhere**, the pin moves to the tagged commit before 0.4.0 is released
  (RDM-8.11).

## Consequences

ADM-2.8, TST-3.5 and the 0.4.0 row of RDM-5 change. No Accipiter contract changes.
