# 0079 — Under which name a DuckDB source is attached

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-06. **Status:** accepted; changed by decision 0126 (0.6.0).

## Context

EXD-4.1, EXD-4.9 and EXD-4.11 attached a source "under the plan's catalog name" and keyed its
credentials by `data_source`. But a Menura `data_source` is a logical name, not an identifier of
the SQL (PLN-1, EXE-1.3). Two-part relations name a schema of the connection's default database
(EXE-1.4), which every Menura case with expected rows uses (CS-4.2). The rules also did not say
which manifest table a relation reads (#148).

## Decision

Option A of #148 (EXD-3.6, EXD-4.1, EXD-4.9, EXD-4.11):

- The needed tables are the `source` values of `lineage[].physical_inputs` (PLN-4.5), each matched
  to the manifest table whose `physical` equals it.
- A three-part `c.s.t` is read from the database attached under `c`.
- A two-part `s.t` is read from the default database. The executor attaches its `location`
  read-only and makes it the default (`USE`); that creates nothing (EXD-3.6).
- The tables under one name must share one `location`; otherwise the request fails with
  `ACC_EXD_PIN_KIND_UNSUPPORTED`. A needed `source` with no manifest table fails with
  `ACC_EXD_SOURCE_UNAVAILABLE`.
- `executors.duckdb.sources.<name>` is keyed by the first part, or by `data_source` for the
  default database.

## Consequences

No new code. The Menura conformance cases of EXD-8.1 run against a DuckDB file made the default
database.
