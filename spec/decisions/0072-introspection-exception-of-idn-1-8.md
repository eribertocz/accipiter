# 0072 — The introspection exception of IDN-1.8

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-05. **Status:** accepted.

## Context

IDN-1.8 forbids forwarding the received token to any other service, but IDN-9.5 sends it to the
introspection endpoint of its issuer, as RFC 7662 requires. Raised while implementing #125.

## Decision

| Rule | Change |
|---|---|
| IDN-1.8 | Names the one exception: the introspection endpoint of the issuer that issued the token (IDN-9.5) |

## Consequences

The token still never reaches a data store, Mergus or any server other than its own issuer.
