# Jobs: principles, life cycle and background queries

## Purpose

A **job** is a request whose result is not delivered in the same response: it is stored for a
time and collected later. There are four kinds: background query, export, set of pages and
warming. This file states what they share, how a result is collected, and the background query.

## Depends on

[`export.md`](export.md), [`pages.md`](pages.md), [`warm.md`](warm.md), [`check-and-estimate.md`](check-and-estimate.md), [`../request-path.md`](../request-path.md) (REC-1.1, REC-1.6, REC-8.4, REC-10), [`../session/tickets.md`](../session/tickets.md) (SES-7.6), [`../limits/lanes-and-fairness.md`](../limits/lanes-and-fairness.md) (LIM-8), [`../cache.md`](../cache.md) (CCH-2.1, CCH-4.3), [`../errors.md`](../errors.md) (ERR-1.7).

## JOB-1 Principles

- **JOB-1.1.** A job goes through the same ten stages as any request (REC-1.1), in the lane `background` (or `warm` for warming). It has a `request_id`, audit records and a receipt like any other.
- **JOB-1.2.** When created, a job pins model, publication, `reference_time` and `time_zone`, and keeps them even if the ticket expires or is closed (SES-7.6).
- **JOB-1.3.** Accipiter notifies no external address when a job ends (REC-1.6). The client finds out by reading the status.
- **JOB-1.4.** Every stored result of a job is encrypted and has a quota per user, a total cap and an expiry. Nothing is stored without a deletion date.
- **JOB-1.5.** A job of another user and a nonexistent one answer the same (ERR-1.7).

## JOB-2 Life cycle

- **JOB-2.1.** States: `queued`, `running`, `succeeded`, `failed`, `cancelled` and `expired`. The last four are final.
- **JOB-2.2.** The queue of jobs lives in the shared work storage: any replica of Accipiter can take a queued job, and restarting a replica loses none of those queued.
- **JOB-2.3.** If the replica that executes a job goes down, the job returns to the queue **once** **[Default]**. If it is interrupted again, it ends as `failed` with `ACC_JOB_INTERRUPTED`.
- **JOB-2.4.** The status reports: kind, state, instants of creation, start and end, approximate position in the queue, progress (EXD-7.1), expiry of the result and, if it failed, its `accipiter.error` document.
- **JOB-2.5.** The client MAY ask the status request to wait up to 30 seconds for the job to change state, with the standard header `Prefer: wait=<seconds>` (RFC 7240). It therefore need not poll in a loop.
- **JOB-2.6.** Each user can list their jobs that have not expired.
- **JOB-2.7.** Cancelling follows LIM-8. A cancelled job stores no result.
- **JOB-2.8.** Creating a job accepts `idempotency_key` (REC-10): a retry returns the same job.

## JOB-3 Collecting the result

- **JOB-3.1.** Only the identity that created the job collects a result, with a token valid at that moment.
- **JOB-3.2.** **Current permissions.** Before delivering, Accipiter compiles the stored request again with the security context of the current token and what the job pinned. If the `cache_key.key` obtained differs from the one that produced the result, the permissions changed: the result is removed and the collection fails with `ACC_JOB_PERMISSIONS_CHANGED`. A result is never delivered with permissions the user no longer has.
- **JOB-3.3.** The result can be collected several times while it has not expired. Each collection produces its audit record and its receipt, with the same `computed_at` and the same fingerprint.
- **JOB-3.4.** The result expires 24 hours after the job ends **[Default]**. Once expired, it is removed and the job becomes `expired`.
- **JOB-3.5.** If the publication or the model of the job is withdrawn (SES-6.8, SES-6.9), its stored results are removed and the collection fails with the corresponding code.
- **JOB-3.6.** A stored result is read only after its seal is verified (as CCH-4.3). If it does not verify, it is removed and the collection fails with `ACC_JOB_RESULT_CORRUPT`.

## JOB-4 Background query

- **JOB-4.1.** It requires `accipiter:query` and `accipiter:background`.
- **JOB-4.2.** It uses the limits of the lane `background`. Exceeding them produces the same errors as in an immediate query.
- **JOB-4.3.** **Move to background (details REC-8.4).** When an immediate query with `allow_background = true` reaches the timeout of its lane, it is cancelled in that lane and a job is created with the same request and the same pinned state, which **starts again** in the lane `background`. The client receives the identifier of the job. **[Default: the work already done is lost, in exchange for not occupying processes of the interactive lane with long queries; the prior estimate (LIM-6.4) avoids most of these cases]**
- **JOB-4.4.** If the result of the job is cacheable, it is also stored in the result cache (CCH-2.1).

## Fields, configuration and codes

Scopes are written without the prefix `accipiter:`.

| Method and path | Function | Scope |
|---|---|---|
| `POST /v1/jobs` | Create a background query | `query`, `background` |
| `GET /v1/jobs` | List one's own | `query` |
| `GET /v1/jobs/{id}` | Status (accepts `Prefer: wait`) | `query` |
| `GET /v1/jobs/{id}/result` | Collect | `query` |
| `DELETE /v1/jobs/{id}` | Cancel | `query` |
| `POST /v1/exports` | Create an export | `query`, `export` |
| `GET /v1/exports/{id}` | Status | `query`, `export` |
| `GET /v1/exports/{id}/file` | Download | `query`, `export` |
| `POST /v1/pages` | Create a set of pages | `query` |
| `GET /v1/pages/{id}/{n}` | Page `n` | `query` |
| `POST /v1/query/check` | Check and estimate | `query` |

```toml
[jobs]                                # from 0.11.0 (ADM-2.12)
result_ttl_seconds = 86400
max_concurrent_per_user = 4
max_stored_bytes_per_user = "20GB"
max_stored_bytes_total = "500GB"
requeue_on_interruption = 1
status_wait_max_seconds = 30

[jobs.exports]
formats = ["parquet", "arrow"]
max_rows = 100000000
max_bytes = "8GB"
file_ttl_seconds = 86400

[jobs.pages]
max_page_rows = 10000
idle_ttl_seconds = 1800
max_ttl_seconds = 14400
```

| Code | Rule | Class |
|---|---|---|
| `ACC_JOB_NOT_FOUND` | JOB-1.5 | `not_found` |
| `ACC_JOB_NOT_READY` | JOB-3 | `conflict` |
| `ACC_JOB_EXPIRED` | JOB-3.4 | `gone` |
| `ACC_JOB_INTERRUPTED` | JOB-2.3 | `internal` |
| `ACC_JOB_PERMISSIONS_CHANGED` | JOB-3.2 | `gone` |
| `ACC_JOB_RESULT_CORRUPT` | JOB-3.6 | `internal` |
| `ACC_JOB_USER_QUOTA` | JOB-1.4 | `rate_limited` |
| `ACC_JOB_STORAGE_FULL` | JOB-1.4 | `unavailable` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A job and an immediate query with the same request | Same fingerprint | JOB-1.1 |
| 2 | The ticket is closed while the job runs | The job ends with what it pinned | JOB-1.2 |
| 3 | A request with a notification address | Rejected for an unknown field | JOB-1.3 |
| 4 | Collecting a job of another user | The same as nonexistent | JOB-1.5 |
| 5 | A replica restarts with jobs queued | None is lost | JOB-2.2 |
| 6 | The replica that executes a job goes down | It returns to the queue once | JOB-2.3 |
| 7 | Status with `Prefer: wait=30` | Answers when the state changes, or at 30 s | JOB-2.5 |
| 8 | A retry of the creation with the same key | The same job | JOB-2.8 |
| 9 | A role is taken from the user before collecting | `ACC_JOB_PERMISSIONS_CHANGED`; result removed | JOB-3.2 |
| 10 | Collecting twice | Two audit records, two receipts, same fingerprint | JOB-3.3 |
| 11 | Collecting after 24 h | `ACC_JOB_EXPIRED` | JOB-3.4 |
| 12 | A publication withdrawn with stored jobs | Their results are removed | JOB-3.5 |
| 13 | A stored result with one byte altered | `ACC_JOB_RESULT_CORRUPT`; no data | JOB-3.6 |
| 14 | An immediate query that reaches the timeout, with `allow_background` | Returns a job, which runs in `background` | JOB-4.3 |
| 15 | A user who exceeds their storage quota | `ACC_JOB_USER_QUOTA` | JOB-1.4 |
