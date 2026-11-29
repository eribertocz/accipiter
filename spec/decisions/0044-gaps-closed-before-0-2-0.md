# 0044 — Gaps closed before the 0.2.0 issues

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-29. **Status:** accepted.

## Context

Reading the 0.2.0 scope (full identity and the transport of the API door) for its issues showed
behavior that the specification did not define. Each gap would have made an implementer invent.

## Decisions

| Gap | Decision | Rules |
|---|---|---|
| Identity must fetch issuer keys over HTTPS, but ENG-1.6 kept HTTP in the doors | An outbound HTTPS client is allowed in `accipiter-identity`, for issuer documents, keys and introspection only | ENG-1.6 |
| No crate was listed for the HTTP server, the HTTPS client and TLS for `tokio` | `hyper`, `hyper-util` and `http` (Hyperium); `tokio-rustls`, `hyper-rustls` and `rustls-pki-types` (rustls organization) | TEC-3 |
| How a developer gets a token of the test issuer, whose keys live only in the running process | `POST /dev/token`, only in development mode; the issuer's properties are fixed | IDN-1.1, IDN-12.7, IDN-12.8, API-1.2 |
| What the simulator prints | One line per check, then the identity and the security context in canonical JSON | IDN-13.4 |
| Which code a client sees for an invalid token, when the exact code must stay hidden | `ACC_IDN_TOKEN_INVALID` | IDN-11.4 |
| Where identity events go before the audit log exists | One line on standard error, without any token or claim value | IDN-11.9 |
| The fixed message of each code (ERR-1.5) and the `type` of a problem document did not exist | A message table, growing with each version; `type` is `urn:accipiter:error:<code>` | ERR-1.10, ERR-3.1 |
| The class of codes whose table gives a status | 401, 403 and 429 map to their ERR-3 class | ERR-3.5 |
| Codes for an unknown path and an unsupported method | `ACC_API_NOT_FOUND`, `ACC_API_METHOD_NOT_ALLOWED` | API-2.9 |
| The network origin behind a proxy that terminates TLS | `tls.forwarded_for_header`, read only in `upstream` mode | API-2.10, IDN-11.7 |
| What a route of a later version does in 0.2.0 | Token, then every listed scope, then 501 `ACC_NOT_YET_AVAILABLE` | API-2.11 |
| `/readyz` before its dependencies exist | It answers like `/healthz` until 0.3.0 | API-9.2b |
| The cross-origin preflight | Allowed headers and methods, max age, exposed headers | API-2.6 |
| Limits of the requests to an issuer | 5 seconds and 1 MiB | IDN-4.4 |
| A resource-server DPoP nonce | Not required | IDN-10.3 |
| Keys the rules named but no example block showed: `resource_name`, `jwks_uri`, `expected_audience`, `allow_external_machines`, `introspection.client_id` | Added to the example blocks, which are the schema (ADM-2.9) | IDN-2.2, IDN-2.4, IDN-8.3, IDN-9, IDN-11.2 |

The error document, its messages, the problem format and the `request_id` are needed by the first
responses of 0.2.0, so ERR-1.1, ERR-1.5, ERR-1.9, ERR-2.1, ERR-3.1, ERR-3.4 and REC-3.1 move from
0.3.0 to 0.2.0.

## Consequences

- 0.2.0 has 113 rules and 0.3.0 has 198. The total is 1033.
- The new crates still need the maintainer's approval in `deny.toml`, given by merging the issue
  that adds them.

## Rules affected

As listed above.
