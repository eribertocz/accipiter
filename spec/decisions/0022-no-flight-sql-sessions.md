# 0022 — No Flight SQL protocol sessions

**Decided by:** Specification author, approved by the maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

The sessions of Flight SQL depend on server state and on cookies, which Accipiter does not use.

## Options considered

- **Chosen:** The session ticket of Accipiter travels as a gRPC header on every call.
- Discarded: Server sessions with cookies.

## Decision

The session ticket of Accipiter travels as a gRPC header on every call.

## Consequences

The analyst sets the header once in the ADBC driver options.

## Rules affected

SQL-2.5, SQL-2.6.
