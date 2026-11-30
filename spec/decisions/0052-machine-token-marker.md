# 0052 — Recognizing a machine token of Keycloak

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-30. **Status:** accepted.

## Context

The attack catalog against real providers (#71, #74) showed that Keycloak 26.4.7 does not set
`sub` equal to `client_id` in service-account tokens (RFC 9068, section 2.2), so under IDN-8.3 a
Keycloak machine passed as an internal user. Hydra 2.3.0 follows the RFC.

## Decision

A per-issuer pair `machine_claim` and `machine_claim_prefix` also marks a machine token (option 3 of
#74). It names no product in code and works for any provider that marks machines in a claim.
Documenting the gap only (option 1) would leave machines unrecognized; hard-coding Keycloak's
marker (option 2) would tie identity to one product.
