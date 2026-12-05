# 0074 — The DuckDB build of 0.3.0 and `chrono`

**Decided by:** Maintainer, on the recommendation of the specification author (FLU-11.3). **Date:** 2026-12-05. **Status:** accepted.

## Context

The `duckdb` crate pinned by Menura 1.2.2 (1.20000.2) requires `arrow` 60, and `arrow` requires
`chrono`, which RustSec declared unmaintained (RUSTSEC-2026-0543). The maintainer does not accept
unmaintained dependencies; `arrow` is moving to its successor `jiff` (apache/arrow-rs#9183), and
no release yet builds without `chrono`. `ducklake` cannot be bundled by this crate, and 0.3.0
reads `live` tables only.

## Decision

| Rule | Change |
|---|---|
| TEC-2 table | `arrow` 60 (the version of the pinned `duckdb`); `duckdb` without default features, with `bundled`, `icu`, `parquet` and `httpfs` |
| TEC-3.5 (new) | Accipiter's code never uses `chrono`; it is accepted only through `arrow` and `duckdb`, with the advisory ignored in `deny.toml` for that reason, until an `arrow` release without it |
| EXD-2.4 | In 0.3.0 the extensions are `icu`, `parquet` and `httpfs`; `ducklake` enters with versioned tables |

## Consequences

The ignore of RUSTSEC-2026-0543 is temporary and names this decision. The `dependencies` check
still denies every vulnerability.
