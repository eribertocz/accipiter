# 0026 — One cryptographic library; own token validation and JWS signing

**Decided by:** Maintainer. **Date:** 2026-11-28. **Status:** accepted.

## Context

The most used Rust JWT crate declares itself passively maintained, which fails the dependency rule.

## Options considered

- **Chosen:** All cryptography goes through `aws-lc-rs`; a thin layer of Accipiter validates tokens and signs JWS over it.
- Discarded: `jsonwebtoken`.

## Decision

All cryptography goes through `aws-lc-rs`; a thin layer of Accipiter validates tokens and signs JWS over it.

## Consequences

The layer is tested against RFC examples and the attack catalog; no primitive is implemented.

## Rules affected

TEC-3.1, TEC-4.1.
