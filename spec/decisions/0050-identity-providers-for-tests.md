# 0050 — The two real identity providers of the tests

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-30. **Status:** accepted.

## Context

TST-3.2 asks for Keycloak and a second provider of another product family, and left the second
open. The 0.2.0 release needs the attack catalog against real providers (roadmap, security gate).

## Decision

Keycloak 26.4 or later (it supports DPoP, IDN-10.3) and Ory Hydra 2. Hydra is a different code base
and model (a pure OAuth 2.0 server without its own user store), issues JWT access tokens, and its
client-credentials tokens carry `sub` equal to `client_id`, which exercises IDN-8.3. Both run in CI
as service containers pinned by digest, configured by the tests themselves with invented data.

## Rejected

- Authentik and ZITADEL: heavier to run in CI, with a database each.
- Dex: does not issue JWT access tokens with the claims the catalog needs.
