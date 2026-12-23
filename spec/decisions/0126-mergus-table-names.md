# 0126 — Which table of Mergus a query reads

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-23. **Status:** accepted.

## Context

Decision 0079 matched a `source` of the plan to the manifest table whose `physical` equals it. It
was taken in 0.3.0, before Accipiter read any catalog of Mergus, from the published examples,
whose `physical` (`gold.orders`) looks like a relation. Mergus states the contrary:

- the `source` of a relation is the `name` of its table, never `physical`, and the executor
  resolves it to the physical table (MG-REQ-0219.1, `contracts/consumers.md`);
- `physical` is `<name>__<hash>` (MG-REQ-1201.2, from v0.7.0), stored as **one** identifier with
  its dots, in the default schema of the DuckLake catalog.

The demo project of Mergus v0.8.0, published here by the program, confirms it: `name`
`gold.sales.orders`, `physical` `gold.sales.orders__4f6c20f8`, one table in the schema `main`, and
`gold.sales.orders` in the catalog documents.

So no publication written by the `mergus` program could be queried: every request ended in
`ACC_EXD_SOURCE_UNAVAILABLE`. The tests did not see it because they built the lake and its
manifest by hand, with the name the executor expected. The same cause hid a second defect: the
version check of EXD-4.6 compared the version of each period of a partitioned table with the one
version of the table; the tests removed `partitions` from the state.

## Decision

- **The `name` finds the table**, in the executor (EXD-4.1), the receipt (RCP-2.3) and the
  personal-data marks (AUD-4.5). `physical` only says where to read. No fallback to `physical`:
  two ways to find a table could give two tables.
- **A view with the name the SQL uses (EXD-4.1b).** Accipiter cannot change the SQL (REC-1.3), and
  DuckLake attached read-only takes no new name, so the name is a view in a database in memory.
  Tried with DuckDB 2.0.1 with external access off and the configuration locked: the view works,
  filters and column selection reach the DuckLake scan, and creating one takes about 2 ms.
- **The needed tables also come from `data_versions`**, which lists every relation scanned. A
  `COUNT(*)` alone over a DuckLake table then finds its table, and its receipt states it. No SQL
  text is read (decision 0081, option C).
- **The version of a named period** is compared with the `snapshot_id` of the catalog. The state
  and the manifest are of the same publication, and the catalog is attached at that snapshot, so
  the read gives each period at its listed version.
- **A real publication as test data (TST-3.5a).** Accipiter's tests read what the program wrote,
  not what its author believed it writes.

Rejected: rewriting the SQL (REC-1.3, and the cache key of Menura names the SQL); asking Mergus to
store its tables under other names (its rule is right, and v0.8.0 is published).

## Consequences

Replaces the first point of decision 0079 and, for DuckLake, the first of 0081. EXD-3.6, EXD-4.1,
EXD-4.6, AUD-4.5, RCP-2.3 and TST-3.5 change; EXD-4.1a, EXD-4.1b and TST-3.5a are new. 0.6.0 waits
for it: without it, 0.6.0 cannot serve one table of Mergus. No contract of Accipiter changes.
