# 0101 — A query with a ticket: conflict order, `reference_time` comparison, `data_as_of` and the retention term

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-13. **Status:** accepted.

## Context

Issue 228, found while implementing issue 227, raised five gaps:

1. REC-5.1 did not place `ACC_REC_SESSION_CONFLICT` relative to the triggers of SES-7.4.
2. REC-5.1 did not say how "different" is compared.
3. RCP-2.8 said `audit.retention_days` was required since 0.3.0. No released version requires it, and the rule did not say how to find the start of a period.
4. RCP-2.5a did not say what an invalid `data_as_of` gives.
5. SES-7.5 did not say what happens when the retry's plan has other result columns than the first attempt, whose columns a door may already have written.

## Decision

- **Conflict first.** The conflict depends only on the request and the ticket. It comes right after the ticket checks (SES-2.4) and before the gone triggers.
- **Text comparison.** `reference_time` and `time_zone` are compared byte for byte with the ticket's `ref` and `tz`. The client copies them from the description of the session, and a strict comparison has one meaning on every replica. Comparing instants was rejected: it would accept two texts the ticket did not hold.
- **Retention term in 0.4.0.** `audit.retention_days` becomes required from 0.4.0 (AUD-9.1), and the period start is 00:00:00Z of the UTC day of the start record (AUD-5.1). Using `readable_until` alone was rejected: it would state a repeat date beyond the life of the audit record that proves the result.
- **Invalid `data_as_of`.** It counts as none. The table counts as `data_stale` when it has a target, as decision 0093 decided for an invalid `fresh`. Rejecting the publication would stop a whole environment for one field.

- **Retry and columns.** A header that announces the columns counts as data that has left, so after it there is no retry (`ACC_EXD_VERSION_EXPIRED`). Before it, the retry gives the door its own columns. Failing with `ACC_REC_RESULT_SCHEMA_MISMATCH` was rejected: that code means an engine that broke its plan, and it raises an alarm. Keeping the first model was rejected: it would serve a model that is no longer active (REC-5.2).

## Consequences

- REC-5.1, RCP-2.5a, RCP-2.8 and SES-7.5 change, with test cases 31 and 32 of `request-path.md`, test case 14 of `user-receipt.md` and test cases 48 and 49 of `tickets.md`.
- A 0.3.1 configuration needs `audit.retention_days` added before it runs on 0.4.0.
