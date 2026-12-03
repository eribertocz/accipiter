# 0071 — Details of the 0.3.0 audit records

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-03. **Status:** accepted.

## Context

Implementing the audit component (#121) found seven points that change what the audit log holds
(#122). The implementer's recommendation is taken on each.

## Decisions

| Gap | Decision | Rules |
|---|---|---|
| Kind of a rejected request | `request`, phase `end`, with the purpose of the function received; `security` only for events that are not one request's outcome | AUD-2.2 |
| Values of `outcome.status` | `ok`, `error`, `cancelled`; `outcome.code` exactly when not `ok` | AUD-3.5 |
| What a `system` record names | `asked.action` from a closed list of events; `outcome` the status and code | AUD-3.5 |
| Microseconds | Truncated toward the past | AUD-3.4, AUD-3.5 |
| Text of `hash` and `prev_hash` | `sha256:` and 64 lower-case hexadecimal digits | AUD-3.5 |
| Start-up and readiness | Not ready until the `startup` record is confirmed; other events answer `ACC_AUD_UNAVAILABLE` meanwhile | AUD-1.2, AUD-3.5 |
| Real-store test | In `accipiter-program/tests/`, which may depend on every shipped crate, so ENG-2.4 is untouched | ENG-2.4 |

## Consequences

No contract change: the fields exist in `accipiter.audit_record` 1.0.0.
