# 0081 — Tables a DuckDB request scans without reading columns

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-06. **Status:** accepted; changed by decision 0126 (0.6.0).

## Context

Decision 0079 attaches only the tables named in `lineage[].physical_inputs` (PLN-4.5). That list
holds the columns each output reads, so a relation scanned without reading a column (`COUNT(*)`)
is in none of them. The Menura case `e6-empty-filter-001` (EXD-8.1) reads `FROM "shop"."orders"`
with an empty lineage, and fails because nothing is attached (#152).

## Decision

Option A of #152 (EXD-4.1):

- Each request also attaches the other `live` `duckdb` tables of the adopted publication, under
  the names of EXD-4.1.
- Under a name with needed tables, only their `location` is attached. Under a name with none, its
  `location` is attached only when all its tables share one; otherwise nothing is attached there.
- Only the needed tables raise `ACC_EXD_PIN_KIND_UNSUPPORTED`, `ACC_EXD_SOURCE_UNAVAILABLE`,
  `ACC_EXD_SOURCE_ENGINE_MISMATCH` or the different-`location` failure.

Option B (a Menura change and a new pin) and option C (reading relations from the SQL text, which
REC-1.3 and EXD-5.7 avoid) were not chosen.

## Consequences

Implemented in #147. All Menura cases of EXD-8.1 can match.
