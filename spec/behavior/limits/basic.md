# Limits: principles, per user and per query

## Purpose

The limits every request meets from the first version that delivers data: per user and per
query. Lanes, fair queuing and the circuit breaker are in the other files of this folder.

Starting fact: the memory cap of DuckDB is per instance. Every worker process has its own
instance and serves one query at a time. A lane is therefore, physically, a **group of worker
processes of its own**, with its memory and its threads.

## Depends on

[`lanes-and-fairness.md`](lanes-and-fairness.md), [`../request-path.md`](../request-path.md) (REC-2.4, REC-8.2), [`../../executors/duckdb.md`](../../executors/duckdb.md) (EXD-3.1, EXD-6.4, EXD-7.2), [`../../architecture/storage.md`](../../architecture/storage.md) (OPS-3.1).

## LIM-1 Principles

- **LIM-1.1.** There is no query without limits. Every execution has a timeout, a maximum of rows, a maximum of bytes and a memory cap. If a lane does not declare one, the general one holds; the general ones always have a value, declared or by default (ADM-10.12).
- **LIM-1.2.** When several limits apply to the same thing, the strictest holds. No request, session or scope can raise a limit (REC-2.4).
- **LIM-1.3.** A rejection by a limit MUST be immediate, MUST say which limit it was and MUST state when to retry (`retry_after_seconds`).
- **LIM-1.4.** Limits protect the service; they are not access control. No code of a limit (`ACC_LIM_`) has the class `unauthenticated` or `forbidden`, and no limit is declared by role, scope or attribute: limits are declared per lane, per user or per issuer only (LIM-4.6). Authorization belongs to identity and to Menura.

## LIM-4 Limits per user

- **LIM-4.1.** A user is the identity (`issuer_id`, `subject`). Limits are per user and per lane.
- **LIM-4.2.** **Requests per minute.** Over the maximum, the request is rejected with `ACC_LIM_RATE`. The window slides over the last 60 seconds, like the brake of IDN-11.7: every admitted request counts, a rejected one does not, and `retry_after_seconds` is the seconds, rounded up, until the oldest counted request leaves the window.
- **LIM-4.3.** **Simultaneous requests.** It counts those queued, executing or being delivered, until the last byte of the answer, also when it comes from a spool (LIM-7.1). Over the maximum, the request is rejected with `ACC_LIM_CONCURRENCY`, with `retry_after_seconds` of 1 **[Default]**: the instant a slot frees cannot be known in advance.
- **LIM-4.4.** **Daily quota (optional).** Seconds of execution in the data store per day, counted in the business time zone. Once exhausted, the request is rejected with `ACC_LIM_QUOTA`, with the time until the reset. Only the function "capabilities" (DIS-7) still answers, because it is where the user reads what they have used (LIM-11.1).
- **LIM-4.4a.** **How it is counted and shared.** What counts is the time a worker process spends on the query, from the moment it takes it until it ends, also when it fails or is cancelled; a request that shares an execution or hits the cache adds nothing (LIM-3.3, LIM-3.4). A request is rejected when what has already ended today reaches the quota: those in progress may go over it, at most by the simultaneous requests of the user. The day changes at midnight in `business_time_zone`, whatever its length that day. Every 30 seconds, each replica with something new writes one object of its own in the work place, `limits/quota/<YYYY-MM-DD>/<chain_id>.json` (AUD-3.5), with the milliseconds of each lane and owner digest (OPS-2.14), and reads those of the other replicas; so one replica knows within a minute what another consumed (OPS-3.1). It also reads those of the day before it is ready (API-9.2), without waiting for a work storage that does not answer (LIM-4.5), and writes its own once more in an orderly stop (ADM-10.3). No replica writes the object of another, so nothing is lost when two write at once, and what a stopped replica consumed still counts. The objects of a day are deleted two days later. An object that cannot be read or is not well formed is left out, and the technical log says so.
- **LIM-4.5.** Requests per minute and simultaneous requests are counted **per replica**: each replica applies its share according to `deployment.expected_replicas` (OPS-3.1). A share is the limit divided by the expected replicas, rounded up, and never below 1. The daily quota is shared through the work storage and known to every replica within a minute (LIM-4.4a). If that storage does not answer, each replica keeps applying the quota with its local count; it MUST NOT stop applying limits or stop serving because of it.
- **LIM-4.6.** The administrator MAY declare different limits for a specific user or for an issuer: `[[limits.overrides]]`, with `issuer`, optionally `subject` and `lane`, and at least one of `requests_per_minute`, `concurrent_requests` and `daily_quota_seconds`. Each value replaces that of the lane, higher or lower: it is the choice of whoever administers, and LIM-1.2 speaks of requests and sessions. For each value, the entry that decides is the one of the user, else that of the issuer; between two of the same kind, the one that names the lane. Two entries with the same `issuer`, `subject` and `lane`, an `issuer` that is not declared, or an entry with no value, are `value not allowed`. A subject of the configuration is never printed nor logged (OPS-5.2).

## LIM-6 Limits per query

- **LIM-6.1.** Time and rows: the lower of that of the plan and that of the lane (REC-8.2). Exceeding them produces `REXE-02` and `REXE-01`.
- **LIM-6.2.** **Result bytes.** Over the maximum of the lane, the execution is cancelled with `ACC_LIM_RESULT_BYTES`. The bytes counted are those of the Arrow record batches the worker process delivers to the main process (the sum of their buffer lengths), before any encoding for the client, so the count is the same whatever format the client asked for.
- **LIM-6.3.** **Memory and temporary disk.** Those of the worker process of its lane (EXD-3.1, EXD-6.4).
- **LIM-6.4.** **Heavy queries.** If the prior estimate (EXD-7.2) classifies the query as heavy and the request carries `allow_background = true` with the required scope, it goes directly to a job. If it does not, it runs in its lane with the limits of that lane **[Default: a request is not rejected because of an estimate, which can be wrong]**. "Goes directly to a job" is answered as JOB-4.3a, with no attempt cancelled. The estimate is asked for only for a request with `allow_background = true`, the scope and `[jobs]`.

## Fields, configuration and codes

| Code | Rule | Class |
|---|---|---|
| `ACC_LIM_RATE` | LIM-4.2 | `rate_limited` |
| `ACC_LIM_CONCURRENCY` | LIM-4.3 | `rate_limited` |
| `ACC_LIM_QUOTA` | LIM-4.4 | `rate_limited` |
| `ACC_LIM_RESULT_BYTES` | LIM-6.2 | `result_limit` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A configuration with no general timeout; one with `timeout_seconds = 0` | The default of ADM-10.12 holds; `value not allowed` | LIM-1.1 |
| 2 | A request that tries to raise its maximum of rows | Rejected (REC-2.4) | LIM-1.2 |
| 3 | 121 requests in one minute | The last receives `ACC_LIM_RATE` with `retry_after_seconds` | LIM-4.2, LIM-1.3 |
| 4 | A result larger than the maximum of bytes | `ACC_LIM_RESULT_BYTES` | LIM-6.2 |
| 5 | Daily quota exhausted | `ACC_LIM_QUOTA` with the time until the reset | LIM-4.4 |
| 6 | The work storage is down | The daily quota keeps being applied with the local count | LIM-4.5 |
| 7 | Two replicas with `expected_replicas = 2` and a limit of 120 per minute | Each replica admits 60 | LIM-4.5 |
| 8 | A query estimated as heavy, with `allow_background` | Goes to a job | LIM-6.4 |
| 9 | A quota of 60 seconds, and a query of 90 seconds that starts with 59 consumed | It ends; the next one receives `ACC_LIM_QUOTA` | LIM-4.4a |
| 10 | Two replicas and a quota consumed by halves in each | Within a minute, both reject | LIM-4.4a, LIM-4.5 |
| 11 | A replica stopped in order and started again, after a user consumed the whole quota | The user is still rejected | LIM-4.4a |
| 12 | The quota on the day a clock change makes 23 hours long | It resets at the next midnight; `retry_after_seconds` says so | LIM-4.4a |
| 13 | An entry for an issuer, another for one user of it, and a third user of another issuer | Each has its own limit | LIM-4.6 |
| 14 | Two entries for the same user and lane; one for an unknown issuer | `value not allowed` | LIM-4.6 |
| 15 | As many complete answers as `concurrent_requests`, whose client takes them slowly, and one request more | `ACC_LIM_CONCURRENCY`, until the last byte of one of them | LIM-4.3 |
| 16 | `GET /v1/capabilities` with the quota spent | 200, with `quota_seconds_used` | LIM-4.4, LIM-11.1 |
