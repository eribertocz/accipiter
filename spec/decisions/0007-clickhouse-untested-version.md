# 0007 — ClickHouse on an untested version

**Decided by:** Maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

ClickHouse is an external server whose version Accipiter does not control, and results may differ between versions.

## Options considered

- **Chosen:** Rejected by default; allowed with an explicit option, and then every receipt carries a warning and nothing is cached.
- Discarded: Always reject.
- Discarded: Always accept.

## Decision

Rejected by default; allowed with an explicit option, and then every receipt carries a warning and nothing is cached.

## Consequences

The operator decides knowingly, and the user is told.

## Rules affected

EXC-2.
