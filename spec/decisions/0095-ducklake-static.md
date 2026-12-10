# 0095 — DuckLake compiled into the binary from a pinned fork of the DuckDB crate

**Decided by:** Maintainer (product and supply-chain risk, FLU-11.3), on the recommendation of the specification author. **Date:** 2026-12-09. **Status:** superseded by decision 0096.

## Context

0.4.0 reads Mergus publications pinned by DuckLake snapshot (EXD-4.4, EXD-4.5), so the DuckDB
executor needs the `ducklake` extension. EXD-2.4 requires every extension to come inside the binary,
built on the four platforms, without downloading code at build time.

The pinned `duckdb-rs` (release 1.20000.2, DuckDB 2.0.0) cannot do this. Its `libduckdb-sys` build
offers no `ducklake` feature. It refuses `DUCKDB_EXTENSION_CONFIGS`, and it fails when CMake
produces an extension library outside its fixed list. Its `httpfs` feature downloads sources at
configure time, needs the system's OpenSSL and libcurl (TEC-3.1), and is unsupported on Windows
(TEC-1.5).

DuckDB itself has what a static build needs: `DUCKDB_<NAME>_DIRECTORY` takes an out-of-tree
extension from a local directory instead of fetching it, and the static-registration API registers
it. `ducklake` is MIT. Its build dependency CRoaring is Apache-2.0 or MIT.

Two ways were offered to the maintainer:

- **A.** Compile `ducklake` statically, from a fork of `duckdb-rs` that adds a `ducklake`
  feature, with `ducklake` and CRoaring vendored as submodules at pinned commits. 0.4.0 reads only
  local DuckLake catalogs.
- **B.** Ship the signed extension binaries of the DuckDB Foundation with each release and load
  them at start-up after checking their SHA-256. This amends "inside the binary", and it would
  bring OpenSSL into the process through `httpfs` (TEC-3.1).

## Decision

**A.** The maintainer chose it on 2026-12-09.

- **Extensions (EXD-2.4).** From 0.4.0 the closed list is `icu`, `parquet` and `ducklake`.
  `ducklake` is compiled from its sources at the commit the pinned DuckDB release pins for it, and
  CRoaring at a pinned commit, on the four platforms. Nothing is downloaded at build time or at run
  time.
- **What 0.4.0 reads.** DuckLake catalogs whose metadata catalog is a local DuckDB file and whose
  data is on local disk. `httpfs` is not present. Object storage, SQLite and PostgreSQL metadata
  catalogs wait for a later version and a decision of their own, because `httpfs` cannot be built
  without OpenSSL and libcurl (TEC-3.1) and the crate cannot build it on Windows.
- **Git source (TEC-2.4, kind 3).** `duckdb` and `libduckdb-sys` are taken from the fork
  `eribertocz/duckdb-rs`, at an exact commit. That commit is the commit of release 1.20000.2 plus
  only the commits that add the `ducklake` feature, with every submodule pinned by commit. The
  added commits are offered upstream. When an upstream release builds the feature, Accipiter moves
  to it and the fork leaves `allow-git`.
- **Licenses.** cargo-deny does not see C and C++ code inside `libduckdb-sys`. `ducklake` (MIT)
  and CRoaring (Apache-2.0 or MIT) are on the TEC-6.2 list. The implementation issue records them
  in the comment of the approved `duckdb` line of `deny.toml`.

## Consequences

- The maintainer creates the fork `eribertocz/duckdb-rs` from `duckdb/duckdb-rs`, which is
  repository administration (FLU-1). An implementation issue adds the feature to the fork and moves
  Accipiter to it. That issue's "Files" name the fork's files as well as Accipiter's.
- EXD-2.4 stays **[To verify]** until CI builds the binary with `ducklake` on the four platforms.
- Still open, and asked of the Mergus specification author:
  - what `catalogs[].location` names: the metadata catalog or the data path (EXD-4.5, EXD-4.11);
  - whether a catalog written by Mergus's DuckDB 2.0.1 is readable by Accipiter's 2.0.0.

  The DuckLake pinned-read issue waits for those answers. The build issue does not.
- Mergus's `cloud` profile (PostgreSQL catalog with data on S3) is not readable in 0.4.0.

## Rules affected

EXD-2.4, TEC-2.4, TEC-3 (DuckDB row).
