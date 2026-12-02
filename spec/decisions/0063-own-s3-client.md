# 0063 — Accipiter's own S3 client

**Decided by:** Specification author (technical decision, FLU-11.1), on the maintainer's instruction that no unmaintained library is used. **Date:** 2026-12-02. **Status:** accepted. Supersedes decision 0062.

## Context

`object_store` 0.14 with its `aws` feature brings `chrono` (RUSTSEC-2026-0543) and `humantime`
(RUSTSEC-2026-0542), both declared unmaintained, and a root certificate list under
`CDLA-Permissive-2.0` (#102). The maintainer does not accept unmaintained dependencies. No other
crate offers S3 without a heavy dependency tree.

## Decision

Accipiter implements the small S3 client it needs (TEC-2.2, TEC-4.3): put, conditional put, get,
head and list, over `hyper` and `hyper-rustls`, already approved. Signature Version 4 is a format
around HMAC-SHA-256 and SHA-256 of `aws-lc-rs`, tested against the examples of the AWS
documentation and against a real S3-compatible server (TST-3.6). The work place and the local
temporary disk are plain files.

| Rule | Change |
|---|---|
| TEC-2 table | `object_store` removed |
| TEC-4 table, TEC-4.3 | The S3 client is implemented inside |
| OPS-2, OPS-2.3 | No crate named; the conditional headers of S3 named |

## Consequences

#102 is closed without widening `deny.toml`. The storage issue (#99) builds the client.
