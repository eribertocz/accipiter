# 0136 — DuckLake catalogs in PostgreSQL and data in object storage, after 1.0.0

**Decided by:** Maintainer, 2026-12-28 (scope, FLU-11.3), on the recommendation of the specification author. **Status:** accepted. Replaces "PostgreSQL in 0.5.0" of decision 0103.

## Context

Decision 0103 left PostgreSQL waiting for the design of its credential, and no version had it. Mergus
0.9.1 refuses to publish to a gold of the profile `cloud`, so there is nothing to read yet.

## Decision

- Accipiter reads the profile `cloud` (catalog in PostgreSQL, data in object storage) in the first
  1.x version after Mergus publishes that way. Until then EXD-2.4 does not change: such a catalog
  answers `ACC_EXD_PIN_KIND_UNSUPPORTED`.
- The remote DuckDB executor (Quack) comes after it, once DuckDB declares Quack stable.

## What a trial showed

On Linux only, with DuckDB 2.0.1, PostgreSQL 16 and a simulated object storage, on 2026-12-27. The
version that builds this verifies it again, on the four platforms and against a real storage.

- The pinned snapshot was read, and writes, other files, other buckets and other PostgreSQL databases
  were refused.
- The catalog must be attached before `enable_external_access` is turned off: the order of EXD-3.2
  fails. The configuration is then locked, so a new publication needs a new worker (EXD-4.8).
- `postgres_query` still works on the attached catalog, so the PostgreSQL role must only read.

## Alternatives rejected

- **Before 1.0.0.** Nothing publishes this way, so it could not be tested against Mergus (TST-3.5).
- **Quack first.** DuckDB calls it beta, and its protocol may still change.

## Consequences

The version that builds it needs decisions of its own for the credentials of PostgreSQL and of the
object storage, and for the pinned extensions `httpfs` and the PostgreSQL one (EXD-2.4a, TEC-6).
