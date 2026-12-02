# 0062 — `object_store` 0.14

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-02. **Status:** superseded by decision 0063.

## Context

TEC-2 approved `object_store` 0.12. Its `aws` feature depends directly on `ring`, which TEC-3.1
and `deny.toml` forbid: all cryptography goes through `aws-lc-rs`. Found while preparing the
storage issue of 0.3.0.

## Decision

`object_store` 0.14, whose `aws` feature uses `aws-lc-rs` (checked with `cargo tree` on 0.14.2:
no `ring`, `aws-lc-rs` 1.19.0, the version of the workspace). It is used without its default
features, with `aws` for `s3://` places and `fs` for the local work place.

| Rule | Change |
|---|---|
| TEC-2 table | `object_store` 0.12 becomes 0.14, features named |

## Consequences

The storage issue adds `object_store` to the approved list of `deny.toml` at 0.14.
