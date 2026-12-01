# 0060 — Limits, introspection and observability of 0.3.0

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-01. **Status:** accepted.

## Context

The review of the 0.3.0 scope found observable behavior that the rules of limits, introspection,
observability and a few smaller places left open.

## Decisions

| Gap | Decision | Rules |
|---|---|---|
| Window of requests per minute | Sliding 60 s, like the brake; only admitted requests count; `retry_after_seconds` until the oldest leaves | LIM-4.2 |
| `retry_after_seconds` of a concurrency rejection | 1 [Default]: when a slot frees cannot be known | LIM-4.3 |
| Per-replica share | The limit divided by the expected replicas, rounded up, at least 1 | LIM-4.5 |
| What "result bytes" counts | The buffer lengths of the Arrow batches the worker delivers, before any client encoding | LIM-6.2 |
| Report of a row maximum at or above 2^32 | `row maximum not below 2^32` on that key | RCP-3.3a, ADM-2.11 |
| The introspection call | After IDN-3, HTTPS `POST` with `token` and `token_type_hint`, `client_secret_basic` from the secrets store, IDN-4.4 limits, HTTPS required outside development mode, cache keyed by the token's SHA-256 and never past `exp`; available from 0.3.0 | IDN-9.5 (new) |
| Restricted technical log | Standard error, JSON lines; the general stream through OTLP | OPS-5.3 |
| Metric names, types and labels | A table; labels never carry user data | OPS-5.4 |
| The OTLP collector as a dependency | Optional, listed in the closed list | OPS-1.6 |
| Forwarding to the security system | Enters with AUD-8.6, in 0.5.0 | OPS-5.6 |
| Alarms before ADM-6 | An audit `system` record and the metric `accipiter_alarms_total` | OPS-5.7 (new) |
| The conditional-write probe | `accipiter/probes/conditional-write/<start id>`; deleted in the work place, left in the durable place, which has no delete | OPS-2.3 |
| `/readyz` probe frequency | Checked in the background every 5 s [Default]; answers from the last check | API-9.2 |
| The permissions notice text | Normative: exactly the text of the receipt example | RCP-2.7 |
