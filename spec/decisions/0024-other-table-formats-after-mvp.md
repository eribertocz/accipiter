# 0024 — Iceberg, Delta and loose Parquet after 1.0.0

**Decided by:** Specification author, approved by the maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

Each pin kind needs its own pinned read and its own fidelity tests.

## Options considered

- **Chosen:** The MVP supports the pins `ducklake_snapshot` and `live`; the others are rejected with a code.
- Discarded: Including them in the MVP.

## Decision

The MVP supports the pins `ducklake_snapshot` and `live`; the others are rejected with a code.

## Consequences

A publication with other pins is adopted, and the tables Accipiter can read are served.

## Rules affected

EXD-4.12, RDM-6.
