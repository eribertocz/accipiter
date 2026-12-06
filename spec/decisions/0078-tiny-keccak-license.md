# 0078 — `CC0-1.0` for `tiny-keccak` only

**Decided by:** Specification author (technical decision, FLU-11.1); the maintainer approves the license exception by merging (TEC-6.3). **Date:** 2026-12-06. **Status:** accepted.

## Context

`arrow` 60, required by `duckdb` (decision 0074), brings `arrow-select` → `ahash` with its default
features → `const-random` → `const-random-macro` → `tiny-keccak` 2.0.2, licensed `CC0-1.0` only
(#142). Nothing in Accipiter's manifests can remove it. `CC0-1.0` is a public-domain dedication,
not copyleft. `tiny-keccak` runs only inside a procedural macro at build time; it is not linked into
the binary, so it is not a second cryptographic library in Accipiter (TEC-3.1).

## Decision

Option A of #142: TEC-6.2 allows `CC0-1.0` for the crate `tiny-keccak` only, as a `deny.toml`
exception beside those of `aws-lc-rs`. The general allowed list does not change.

## Consequences

The exception is removed when `arrow` no longer brings `tiny-keccak`.
