# 0013 — Pinned read when attaching the catalog

**Decided by:** Specification author, approved by the maintainer; Mergus decision 0055. **Date:** 2026-11-28. **Status:** accepted.

## Context

Accipiter must not modify the SQL of Menura, yet every table must be read at the version of the publication.

## Options considered

- **Chosen:** The DuckLake catalog is attached pinned to the catalog version of the publication.
- Discarded: Adding version clauses to the SQL.

## Decision

The DuckLake catalog is attached pinned to the catalog version of the publication.

## Consequences

A worker process is prepared for one publication at a time.

## Rules affected

EXD-4.4, EXD-4.5.
