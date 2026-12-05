# 0076 — `duckdb` from its repository, so that `icu` is built

**Decided by:** Specification author (technical decision, FLU-11.1); the maintainer approves the `deny.toml` change by merging (OPS-6.1). **Date:** 2026-12-05. **Status:** accepted. Amends decisions 0074 and 0075.

## Context

The `icu` feature of `duckdb` 1.20000.2 turns on `bundled-cmake`, which needs a `duckdb-rs`
checkout with its DuckDB sources. The crates.io package of `libduckdb-sys` 1.20000.2 has neither
those sources nor `extension/icu`, so `icu` cannot be built from crates.io (#136).

`icu` cannot be left out: without it DuckDB knows only UTC, and Menura's SQL converts to the
pinned time zone (EXD-2.5, REC-2.6; the business time zone is mandatory). Leaving it out would
turn ordinary questions into engine errors.

## Decision

Option B of #136:

| Rule | Change |
|---|---|
| TEC-2.4 | A second kind of git source: a TEC-3 crate whose crates.io package cannot build a required feature, from its public repository at the exact commit of the pinned release, with submodules; back to crates.io when a release can build it |
| TEC-3 table | `duckdb` (and `libduckdb-sys`) from `duckdb/duckdb-rs`, at the commit of release 1.20000.2, features `bundled`, `icu`, `parquet` |
| EXD-2.4, EXD-2.5 | Unchanged: `icu` and `parquet` in 0.3.0 |

The build uses CMake and the DuckDB sources of that commit, on the four platforms (TEC-1.6). It
downloads nothing at build time beyond fetching the pinned repository (decision 0075).

## Consequences

- `deny.toml` `allow-git` names `https://github.com/duckdb/duckdb-rs` beside the Menura repository.
- The build machines and CI need CMake and a C++ compiler; the `platforms` job proves the four targets.
- If the commit of the release cannot be identified, or the CMake build of `icu` fails on a
  platform, the implementation reports it in a `spec-defect` issue.
