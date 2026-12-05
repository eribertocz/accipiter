# 0075 — No `httpfs` in the 0.3.0 DuckDB build

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-05. **Status:** accepted. Amends decision 0074.

## Context

The `httpfs` feature of `libduckdb-sys` 1.20000.2 cannot build on Windows, links the system
OpenSSL and libcurl (against TEC-3.1) and downloads its sources at configure time (#134). 0.3.0
reads only local DuckDB files (EXD-4.9).

## Decision

Option A of #134:

| Rule | Change |
|---|---|
| TEC-2 table | `duckdb` with `bundled`, `icu`, `parquet` |
| EXD-2.4 | The 0.3.0 extensions are `icu` and `parquet`; `ducklake` and the object storage extension enter with remote sources, under TEC-3.1 and without build-time downloads |

## Consequences

Remote and versioned sources need their own build decision before the version that reads them.
