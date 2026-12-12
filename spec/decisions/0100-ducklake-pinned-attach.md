# 0100 — Attaching a DuckLake catalog pinned to the publication

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-12. **Status:** accepted.

## Context

EXD-4.4 and EXD-4.5 pinned a DuckLake catalog to the publication's `snapshot_id`, but the manifest did not say where the metadata catalog is: MG-REQ-0254 allowed "the catalog URL, path or object-store prefix", and the Mergus tests used a data path. Accipiter asked Mergus (Mergus issue 629). Mergus answered with its decision 0100 and MG-REQ-0254.8:

- A DuckLake `catalogs[].location` is the attach string of the metadata catalog, without credentials, and a table's `location` equals its catalog's.
- `catalogs[]` gains `data_path`, the data files' directory or prefix (manifest contract 1.3.0).
- Mergus uses three catalog forms, one per storage profile: a DuckDB file, SQLite, and PostgreSQL with object storage.
- Mergus promises no reading by a DuckDB older than the one it pins.

## Decision

- The executor attaches each catalog once with `ATTACH '<location>' AS <name> (READ_ONLY, SNAPSHOT_VERSION <snapshot_id>, DATA_PATH '<data_path>')`. It leaves out `DATA_PATH` when the manifest has none, so the catalog's own metadata applies, as Mergus allows.
- The statement is built only from the manifest. Its string values are SQL literals with `'` doubled, so a location cannot change the statement. Menura's SQL still carries no version clause (REC-1.3).
- 0.4.0 reads only the `local` form of Mergus: a `ducklake:<file>` catalog with local data. This keeps the extension list of EXD-2.4 and decision 0096 (`icu`, `parquet`, `ducklake`). `sqlite`, `postgres`, `httpfs` and `azure` each enter with the version that first reads that form, after a decision of its own. A request for a table in another form gets `ACC_EXD_PIN_KIND_UNSUPPORTED`, as for an unsupported pin, and the publication is still adopted.
- A table whose `location` differs from its catalog's breaks MG-REQ-0254.8. It is treated as a table this version cannot read, not guessed at.

## Not decided here

- **The Mergus pin.** ADM-2.8, TST-3.5 and RDM-5 move to the Mergus commit that publishes schema 1.3.0, once Mergus issue 632 merges.
- **The DuckDB version.** Mergus writes with DuckDB 2.0.1, Menura pins 2.0.0, and EXD-2.1 follows Menura.

## Consequences

EXD-2.4 and EXD-4.5 change, with test cases 24 to 27 of `executors/duckdb.md`. No contract of Accipiter changes.
