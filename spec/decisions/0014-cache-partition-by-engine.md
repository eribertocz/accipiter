# 0014 — Cache partitioned by dialect and engine version

**Decided by:** Menura specification author. **Date:** 2026-11-28. **Status:** accepted.

## Context

The same key must never return a result computed by an engine that could answer differently.

## Options considered

- **Chosen:** The cache is partitioned by dialect and exact engine version, not by Menura version.
- Discarded: Partitioning also by compiler version.

## Decision

The cache is partitioned by dialect and exact engine version, not by Menura version.

## Consequences

An engine upgrade starts an empty partition; a Menura upgrade keeps the cache.

## Rules affected

CCH-1.3a.
