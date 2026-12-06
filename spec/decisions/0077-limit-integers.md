# 0077 — Integer limits are at least 1

**Decided by:** Specification author (technical decision, FLU-11.1). **Date:** 2026-12-05. **Status:** accepted.

## Context

ADM-2.9 did not say whether the integer keys of `[limits.defaults]` accept 0 or negative values
(#139). A negative value means nothing; 0 leaves LIM-4.2 without a retry time, runs no query
(0 workers, 0 threads), or forbids every result (0 rows, 0 seconds).

## Decision

Option B of #139: `timeout_seconds`, `max_rows`, `requests_per_minute`, `concurrent_requests`,
`workers`, `worker_threads` and `audit.retention_days` are integers of at least 1. 0 or a negative
value is `value not allowed` (ADM-2.9, ADM-2.11).

## Consequences

A limit is turned off by a large value, never by 0.
