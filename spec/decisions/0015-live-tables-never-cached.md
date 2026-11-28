# 0015 — Live tables are never cached

**Decided by:** Specification author, approved by the maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

A table without versions gives no way to know whether a stored result is still true.

## Options considered

- **Chosen:** Results over live tables are never stored in the cache.
- Discarded: Caching them for a short declared time.

## Decision

Results over live tables are never stored in the cache.

## Consequences

Queries over live tables always reach the data store.

## Rules affected

CCH-2.2.
