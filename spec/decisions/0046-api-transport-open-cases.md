# 0046 — API transport cases left open

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-29. **Status:** accepted.

## Context

The implementation of the API transport (#43) found observable cases that the rules did not
settle (#51).

## Decisions

| Case | Decision | Rules |
|---|---|---|
| What counts as a token outside the header | `access_token` as a query parameter, a top-level JSON member, a form field or a cookie name (RFC 6750); checked before the header token, even when that one is valid. Other cookies are ignored | IDN-1.5, IDN-1.6 |
| Where the 501 names the operation and its version | Two additional members of the error document: `operation` and `available_in` | API-2.11, RDM-4.1 |
| The order of checks on a route of a later version | Brake, token location, token, media type, query parameters, scopes, 501. The route table lists the declared query parameters, checked by `openapi` | API-2.5, API-2.11 |
| `scope` in a 401 without a token | Space-separated, in description order; left out when the function needs none or the path is unknown | IDN-11.3 |
| The brake | Sliding 60 s window; the 21st attempt gets 429; every `invalid_token` rejection counts; only paths that need a token; problem body with `retry_after_seconds`, no `WWW-Authenticate`; the first check | IDN-11.7 |
| The network origin with a missing or bad forwarded header | The address of the connection | API-2.10 |
| CORS from an origin not allowed | Preflight 403 `ACC_API_ORIGIN_NOT_ALLOWED`; other requests processed without `Access-Control-*`; allow and expose headers only to allowed origins; preflight to an unknown path 204 without allowed methods | API-2.6 |
| `Cache-Control: no-store` in 0.2.0 | On every response | API-2.7 |
| Unknown query parameters on health checks and metadata | 400; without a body on the health checks | API-2.5, API-9.3 |
