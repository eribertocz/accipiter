# 0006 — DuckDB in separate worker processes

**Decided by:** Maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

The memory cap of DuckDB is per instance, and a query that exhausts memory must not bring the service down.

## Options considered

- **Chosen:** DuckDB runs in worker processes separate from the main process, one query at a time per process.
- Discarded: DuckDB inside the main process.
- Discarded: A remote DuckDB server.

## Decision

DuckDB runs in worker processes separate from the main process, one query at a time per process.

## Consequences

A lane is a group of processes of its own; a lost process fails one request only.

## Rules affected

EXD-1, LIM-2.5.
