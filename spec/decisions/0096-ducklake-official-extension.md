# 0096 — DuckLake from the signed extension of the DuckDB project, not from a fork

**Decided by:** Maintainer (product and supply-chain risk, FLU-11.3), on the recommendation of the specification author. **Date:** 2026-12-10. **Status:** accepted. Supersedes decision 0095.

## Context

Decision 0095 chose to compile `ducklake` into the binary from a fork of `duckdb-rs`
(`eribertocz/duckdb-rs`), because the crate offers no `ducklake` feature. Before any work was
merged, the maintainer asked for the official, supported way and no patches of upstream code.

What was checked on 2026-12-10:

- `duckdb-rs` at its latest commit still has no `ducklake` feature, and no upstream issue or pull
  request proposes one. A fork would have to be kept by Accipiter alone.
- Another Rust product that embedded DuckDB through a fork of `duckdb-rs` moved away from the fork
  for DuckLake (spiceai issue 15686), by loading a DuckDB installed on the host. That route breaks
  EXD-2.1 and is not taken.
- The DuckDB project distributes its extensions, `ducklake` among them, as binaries built and
  signed by the project for each DuckDB version and platform, including the four of TEC-1.5. Mergus
  already loads signed extensions this way, from `duckdb-rs` with `bundled`, on Linux, macOS and
  Windows (Mergus decision 0032).

## Decision

- **Source of `ducklake` (EXD-2.4).** The extension binary that the DuckDB project publishes and
  signs for the pinned DuckDB version and each platform of TEC-1.5. Accipiter does not compile it
  and patches nothing.
- **Pinning.** The repository pins, per platform, the address of the file and the SHA-256 of the
  extension as loaded. A build step that runs before compilation fetches it and fails on any
  difference. The compiler and build scripts never download anything.
- **Inside the binary.** The binary embeds the file, so each platform keeps one binary (TEC-1.5).
  While preparing the connection, the worker writes it to its private temporary directory, checks
  the SHA-256 again and loads it with the engine's signature check on. A difference stops the worker
  (`ACC_EXD_ENGINE_VERSION`). Nothing is downloaded at run time (EXD-2.3).
- **Git sources (TEC-2.4).** Back to two kinds. `duckdb` stays at the release commit of
  `duckdb/duckdb-rs` (decision 0076). The fork is not used and does not enter `allow-git`.
- **What 0.4.0 reads.** Unchanged from 0095: DuckLake catalogs whose metadata catalog is a local
  DuckDB file and whose data is on local disk. `httpfs` waits for its own decision.
- **License.** `ducklake` is MIT. The signed binary contains CRoaring (Apache-2.0 or MIT).

## Consequences

- Issue 207, written for the fork, is rewritten for this decision. The fork
  `eribertocz/duckdb-rs` is no longer needed; deleting it is the maintainer's choice.
- The trust placed in the DuckDB project grows from its sources to its signed builds of one
  extension. The SHA-256 pin means a changed file is never loaded.
- EXD-2.4 stays **[To verify]** until CI shows the signed `ducklake` loading into Accipiter's DuckDB
  build on the four platforms.
- The questions to the Mergus specification author listed in 0095 stay open.

## Rules affected

EXD-2.4, TEC-2.4, TEC-3 (DuckDB row).
