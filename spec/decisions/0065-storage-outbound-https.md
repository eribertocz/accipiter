# 0065 — The S3 client may use the outbound HTTPS libraries

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-02. **Status:** accepted.

## Context

Decision 0063 has `accipiter-storage` implement its own S3 client over `hyper`, `hyper-util` and
`hyper-rustls`, but ENG-1.6 allowed those libraries only in `accipiter-identity` and
`accipiter-program` (#105).

## Decision

| Rule | Change |
|---|---|
| ENG-1.6 | A third exception: `accipiter-storage`, only for its S3 client (TEC-4.3, OPS-2) |

## Consequences

The `boundaries` check of CI allows the three libraries in `accipiter-storage`; the storage issue
(#99) changes it.
