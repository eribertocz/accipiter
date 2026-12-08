# 0091 — Session tickets: format, keys, causes, routes and their records

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-08. **Status:** accepted.

## Context

Issue #191 lists gaps found while preparing the implementation issues of 0.4.0. Those of the
session ticket and of the session routes could not be implemented without guessing: messages of
the session codes, the exact causes of an invalid ticket, the record of a session route, the
bodies of the routes, the `env` claim, the exact ticket format, key rotation, renewing an expired
ticket, the defaults of a session in the past, a duration above the maximum, the source of the
time-zone list, a ticket sent twice, the encoding of the owner, and two equal keys.

## Decision

| Gap of #191 | Decision | Rules |
|---|---|---|
| 1 | One fixed message for each `ACC_SES_*` code of 0.4.0 and for `ACC_REC_SESSION_CONFLICT` | ERR-1.10 |
| 2 | Eleven audit-only causes, `ACC_SES_TICKET_TOO_LARGE` to `ACC_SES_TICKET_CLOSED`, one per check of SES-2.4, and `ACC_SES_TICKET_MISSING`. Their class is `None: it is an event`, so they need no message; the client receives `ACC_SES_TICKET_INVALID` | SES-2.6 |
| 3 | No new `purpose`: a session route is recorded with `purpose = "query"` and its `operationId` in `asked.action`, in one end record written before the answer. The audit record contract does not change. An invalid ticket is part of the end record of its request, never a `security` record | AUD-2.1, AUD-2.1a, AUD-2.5 |
| 4 | The bodies of open and renew and the answer of news are API shapes in `openapi.yaml`, like the administration bodies, not contract documents; unknown members answer `ACC_REC_REQUEST_MALFORMED`. Renew accepts only `reference_time`. News answers `session_id`, `changed` and `usable`. Close answers 204 | SES-3.10, SES-5.2, SES-5.4, SES-5.7 |
| 5 | `env` is the value of `mergus.environment`, to which a `manifest_id` belongs | SES-2.4 |
| 6 | `contracts/session-ticket.md`: header `alg`, `typ`, `kid` (RFC 7638 thumbprint, as RCP-4.3); `iat` and `exp` NumericDate integers; `ref` the text the client sent or a UTC default with six fractional digits; `crit` refused; unknown members and claims ignored, so that N reads what N+1 writes (ADM-8.3) | SES-2.10 |
| 7 | `session-keys/<kid>.json` in the durable place, written only if absent, read at start-up, with each poll of the closed list, and on an unknown `kid`. A retired key verifies until the next key's `signs_from` plus twice `max_duration_seconds`. In 0.4.0 rotation is a restart with a new secret | SES-2.9 |
| 8 | Describe, news and renew accept a ticket that fails only on expiry, up to `max_duration_seconds` after `exp`; later, the client opens a new session | SES-2.6, SES-5.6 |
| 10 | Without `reference_time`, a session opened by `at` takes `at`; one opened by `manifest_id` takes its `published_at` | SES-3.5 |
| 11 | A duration above the maximum is reduced to it and reported with `expiry_shortened`, the same flag as SES-3.7 | SES-3.6 |
| 12 | The names of `pg_timezone_names()` of the DuckDB build, read once from a worker at start-up. Menura exposes no public validation of a name | SES-3.3 |
| 15 | A ticket both in the header and in the body answers `ACC_REC_REQUEST_MALFORMED` on `/session`, even when equal | API-2.3a |
| Owner encoding | Two claims, `issuer_id` and `sub`, compared separately, instead of one `<issuer_id>:<sub>` text | SES-2.5 |
| OPS-4.3 | Start-up compares the keys it reads and refuses two equal ones with `ACC_OPS_KEY_REUSED` | OPS-4.3a |

Two choices avoid changing contract schemas. A new schema under `contracts/schemas/`, or a new
version of an existing one, makes the tests of `accipiter-contracts` fail until the code changes
with it, and a specification change cannot touch the code. So the session bodies live in the API
description, and the session routes reuse the purpose `query`.

## Consequences

The rules SES-2.10, SES-3.10, SES-3.11, SES-5.6, SES-5.7, AUD-2.5, OPS-4.3a and API-2.3a enter
0.4.0. The ticket claims gain `issuer_id`. No released contract changes.
