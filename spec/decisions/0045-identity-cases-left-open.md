# 0045 — Identity cases left open by token validation

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-29. **Status:** accepted.

## Context

The implementation of token validation (#37) found observable cases that the rules did not settle
(#44), and the `error-registry` check of ERR-1.10 required a message for an event code that never
reaches a client.

## Decisions

| Case | Decision | Rules |
|---|---|---|
| Event codes that never reach a client | Need no message, like the exact identity codes | ERR-1.10 |
| A `max_scopes` entry that is not a scope of the service | Configuration error, message `not a scope of the service` | IDN-6.1 |
| A claim read by identity with the wrong JSON type, `exp`, `nbf` and `iat` included | Malformed token | IDN-3.2 |
| `exp`, `nbf` and `iat` with a fraction | Accepted: RFC 7519 allows them; compared at their exact value. A missing `exp` is expired | IDN-3.8 |
| A scope that is not a scope of the service | Dropped, one event per distinct dropped scope, without its text | IDN-6.3 |
| A header with `crit` | Malformed: no extension is understood | IDN-3.2 |
| A key whose `alg` differs from the header's | Signature invalid | IDN-3.6 |
| Two issuers with the same `id` | Configuration error, message `issuer identifier declared twice` | IDN-2.7 |
| A key whose function the build does not offer yet (DPoP, mTLS, introspection, development issuer) | Configuration error `not yet available`: ignoring it would accept tokens without the configured protection | ADM-2.12 |
| How a token of a machine is recognized | `sub` equal to `client_id` (RFC 9068, section 2.2); outside `machine_clients` it is rejected. To verify against the reference providers | IDN-8.3 |
| Retry after a failed key refresh (#53) | No sooner than 30 s per issuer, as IDN-4.3 | IDN-4.2 |
| Freshness without a usable `max-age` (#53) | Counts as zero, so the 5-minute minimum applies; `Expires` is not read | IDN-4.1 |
| `typ` of `application/at+jwt` | Accepted, case-insensitive: RFC 9068 requires both forms | IDN-3.11 |

## Consequences

The `error-registry` check is extended by its own issue, so that event codes need no message.
