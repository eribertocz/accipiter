# 0048 — API door edge cases of 0.2.0

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-11-29. **Status:** accepted.

## Context

The implementation of the API door (#43) found eleven edge cases the rules did not settle (#60).
The interim readings of the implementer are accepted, with a default for `resource_name` and the
RFC 9728 address of the metadata.

## Decisions

| Case | Decision | Rules |
|---|---|---|
| Body size in 0.2.0 | At most 1 MiB is read; larger or unreadable: 500 `ACC_INTERNAL`; REC-2.5 replaces it in 0.3.0 | API-2.8 |
| `request_id` cannot be generated | 500 without body and without `Accipiter-Request-Id` | API-1.3 |
| `Authorization` with another scheme, repeated, or not text | Another scheme: no token; repeated or not text: malformed, counted by the brake | IDN-1.5 |
| IDN-1.5 on paths without a token | Not applied; `access_token` there is an unknown parameter; cookies ignored | IDN-1.5 |
| Other methods on the exempt paths | Only `GET` is exempt; others need a token, then 405 | API-2.9 |
| 405 | Carries `Allow`; no `scope` in `WWW-Authenticate` | API-2.9 |
| Health checks with a non-JSON body | 415 without a body | API-2.8, API-9.3 |
| Issuer in the standard-error line of a rejected token | `-` | IDN-11.9 |
| `resource_name` not configured | `Accipiter` | IDN-11.2 |
| `resource` with a path | The metadata is served, and named, at the RFC 9728 section 3.1 address | IDN-11.2 |
