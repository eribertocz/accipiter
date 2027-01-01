# Jobs: principles, life cycle and background queries

## Purpose

A **job** is a request whose result is not delivered in the same response: it is stored for a
time and collected later. There are four kinds: background query, export, set of pages and
warming. This file states what they share, how a result is collected, and the background query.

## Depends on

[`export.md`](export.md), [`pages.md`](pages.md), [`warm.md`](warm.md), [`check-and-estimate.md`](check-and-estimate.md), [`../request-path.md`](../request-path.md) (REC-1.1, REC-1.6, REC-8.4, REC-10), [`../session/tickets.md`](../session/tickets.md) (SES-7.6), [`../limits/lanes-and-fairness.md`](../limits/lanes-and-fairness.md) (LIM-8), [`../cache.md`](../cache.md) (CCH-2.1, CCH-4.3), [`../errors.md`](../errors.md) (ERR-1.7).

## JOB-1 Principles

- **JOB-1.1.** A job goes through the same ten stages as any request (REC-1.1), in the lane `background` (or `warm` for warming). It has a `request_id`, audit records and a receipt like any other.
- **JOB-1.2.** When created, a job pins model, publication, `reference_time` and `time_zone`, and keeps them even if the ticket expires or is closed (SES-7.6). It also keeps the identity, the roles, the attributes and the scopes of the token that created it, with which it is compiled when it runs; whoever collects it is checked again (JOB-3.2).
- **JOB-1.2a.** **Identifier and records.** The identifier of a job is the `request_id` of the request that created it. Creating it, reading its status, listing and cancelling deliver no data and have the records of API-6. The start and end records of the job are those of its execution (REC-11), with the lane in which it ran; a job cancelled or withdrawn before running has only its end record. Its receipt is kept under that identifier (API-4.2).
- **JOB-1.3.** Accipiter notifies no external address when a job ends (REC-1.6). The client finds out by reading the status.
- **JOB-1.4.** Every stored result of a job is encrypted and has a quota per user, a total cap and an expiry. Nothing is stored without a deletion date. A new job of a user whose stored results already reach `max_stored_bytes_per_user` is rejected with `ACC_JOB_USER_QUOTA`, and one that finds the total at `max_stored_bytes_total`, or the work place at its cap (OPS-2.6), with `ACC_JOB_STORAGE_FULL`. A job that passes either while it stores ends as `failed` with the same code, and what it had stored is removed.
- **JOB-1.4a.** **How it is stored.** Everything of a job (its request, its identity, its state, its error and its result) is sealed with AES-256-GCM under `jobs.encryption_key`, a key used for nothing else (OPS-4.3). The result is an Arrow IPC stream in parts of at most 16 MiB. The associated data binds each object to its job, its kind and its number, and the sealed state holds the number of parts, the rows, the bytes and the fingerprint, so that a part moved, missing or repeated does not verify. No name of an object tells an identity or a value. An object that another key or another version of the form sealed is treated as absent, and is removed when its time comes.
- **JOB-1.6.** **Without the section, no jobs.** An installation without `[jobs]` stores no result: `POST /v1/jobs`, `/v1/exports`, `/v1/pages` and `/v1/batch` answer `ACC_JOB_NOT_ENABLED`, after the scopes; the other routes of jobs answer as for a nonexistent one; `allow_background` is accepted and changes nothing; the capabilities and the list of tools leave those functions out; and no process of the lane `background` starts (LIM-2.5a). An upgrade from 0.10.0 therefore takes no more memory. With the section, `encryption_key`, `max_stored_bytes_per_user` and `max_stored_bytes_total` are required.
- **JOB-1.5.** A job of another user and a nonexistent one answer the same (ERR-1.7).

## JOB-2 Life cycle

- **JOB-2.1.** States: `queued`, `running`, `succeeded`, `failed`, `cancelled` and `expired`. The last four are final.
- **JOB-2.2.** The queue of jobs lives in the shared work storage: any replica of Accipiter can take a queued job, and restarting a replica loses none of those queued.
- **JOB-2.2a.** **Taking a job.** A replica takes a job only when a worker process of its lane is free, with a conditional write of its state (OPS-2.3): of two replicas that try, one runs it. It looks at the queue when it creates a job, when a process becomes free and every second **[Default]**. The next one is the oldest job of the user with the fewest jobs running; between two such users, that of the oldest job. A user has at most `max_concurrent_per_user` jobs running; the others wait. Two replicas that take at the same time may pass that number by one each.
- **JOB-2.2b.** **Limits of the queue.** `queue_length` and `queue_wait_seconds` of the lane `background` count over all the replicas: with the queue full, creating a job answers `ACC_LIM_QUEUE_FULL`, and a job that waits longer ends as `failed` with `ACC_LIM_QUEUE_TIMEOUT`. Creating a job counts in the requests per minute of the lane of its caller, never in their simultaneous requests.
- **JOB-2.3.** If the replica that executes a job goes down, the job returns to the queue **once** **[Default]**. If it is interrupted again, it ends as `failed` with `ACC_JOB_INTERRUPTED`.
- **JOB-2.3a.** **How it is known.** The replica that runs a job renews its state every 10 seconds **[Default]**. Another replica that sees the same state for 60 seconds **[Default]** of its own monotonic clock takes the job as interrupted, whatever the clocks of the two say. A replica that could not renew for 30 seconds **[Default]** cancels its execution, and every write of the state is conditional, so the one that lost the job can no longer end it. With a local work place, which has one replica (OPS-2.9), every job found running at start-up is interrupted. A planned stop returns to the queue the jobs it runs, without counting as an interruption.
- **JOB-2.4.** The status reports: kind, state, instants of creation, start and end, approximate position in the queue, progress (EXD-7.1), expiry of the result and, if it failed, its `accipiter.error` document.
- **JOB-2.5.** The client MAY ask the status request to wait up to 30 seconds for the job to change state, with the standard header `Prefer: wait=<seconds>` (RFC 7240). It therefore need not poll in a loop. The answer comes as soon as the state is other than the one at the arrival of the request, at once when it is final, and otherwise when the time ends; a higher value waits `status_wait_max_seconds`. It carries `Preference-Applied: wait=<seconds>`. A `Prefer` that is not understood is ignored, as that standard says. The request that waits counts in the simultaneous requests of the user.
- **JOB-2.6.** Each user can list their jobs that have not expired. `GET /v1/jobs` answers `{"jobs": [<accipiter.job>, …]}`, the newest first, at most the 1 000 newest. A final job that stores no result (`failed`, `cancelled`) is listed for `result_ttl_seconds` after it ended, and one that became `expired` keeps its status for 24 hours more **[Default]**, so that the client reads `ACC_JOB_EXPIRED` and not a nonexistent job.
- **JOB-2.7.** Cancelling follows LIM-8. A cancelled job stores no result. `DELETE /v1/jobs/{id}` answers as API-6.2: 202 with the job while it ends, which takes at most a few seconds on any replica, and 200 with the job unchanged when it had already ended. Cancelling a job that succeeded does not remove its result.
- **JOB-2.8.** Creating a job accepts `idempotency_key` (REC-10): a retry returns the same job.

## JOB-3 Collecting the result

- **JOB-3.1.** Only the identity that created the job collects a result, with a token valid at that moment.
- **JOB-3.2.** **Current permissions.** Before delivering, Accipiter compiles the stored request again with the security context of the current token and what the job pinned. If the `cache_key.key` obtained differs from the one that produced the result, or the request no longer compiles, the permissions changed: the result is removed and the collection fails with `ACC_JOB_PERMISSIONS_CHANGED`. A result is never delivered with permissions the user no longer has. The model and the publication are those pinned, also when the publication can no longer be read by an execution: a stored result needs only its manifest and its catalog documents, which Mergus keeps. If those cannot be read now, the collection fails as a query would, and the result stays.
- **JOB-3.3.** The result can be collected several times while it has not expired. Each collection produces its audit record and its receipt, with the same `computed_at` and the same fingerprint. A collection is a request with its own `request_id`, that of the header `Accipiter-Request-Id`, and its receipt is read with it (API-4.2); `asked.target` is the identifier of the job. It is delivered as API-3, in the `result_format` of the request of the job; `json` keeps its maximum of rows (REC-2.8), applied when the job runs.
- **JOB-3.3a.** **Too early, or never.** Collecting a job `queued` or `running` answers `ACC_JOB_NOT_READY`, with `retry_after_seconds` of 1; one `failed` or `cancelled` answers the error of the job, with the `request_id` of the collection.
- **JOB-3.4.** The result expires 24 hours after the job ends **[Default]**. Once expired, it is removed and the job becomes `expired`. Collecting it answers `ACC_JOB_EXPIRED`. Every replica removes what it finds past its time, in a pass every minute **[Default]** (OPS-2.5); a collection already started ends.
- **JOB-3.5.** If the publication or the model of the job is withdrawn (SES-6.8, SES-6.9), its stored results are removed and the collection fails with the corresponding code.
- **JOB-3.6.** A stored result is read only after its seal is verified (as CCH-4.3). If it does not verify, it is removed and the collection fails with `ACC_JOB_RESULT_CORRUPT`. Each part is verified whole before a byte of it is delivered. With the first part, or with a `json` result, the client receives that error and no data; with a later one the delivery is cut as a failure in the middle (API-3.7), without a receipt.

## JOB-4 Background query

- **JOB-4.1.** It requires `accipiter:query` and `accipiter:background`.
- **JOB-4.2.** It uses the limits of the lane `background`. Exceeding them produces the same errors as in an immediate query.
- **JOB-4.3.** **Move to background (details REC-8.4).** When an immediate query with `allow_background = true` reaches the timeout of its lane, it is cancelled in that lane and a job is created with the same request and the same pinned state, which **starts again** in the lane `background`. The client receives the identifier of the job. **[Default: the work already done is lost, in exchange for not occupying processes of the interactive lane with long queries; the prior estimate (LIM-6.4) avoids most of these cases]**
- **JOB-4.3a.** **How it is answered.** With 202, `Location: /v1/jobs/<id>` and the job as `accipiter.job`. The job keeps the `request_id` of the query: the attempt that was cancelled has its own start and end records, as a retry of SES-7.5, and ends with the code of the timeout. It happens only while no byte of the result left (API-3.5); a query whose delivery began ends with the timeout as always. If the job cannot be created (JOB-1.4, JOB-2.2b), the answer is the timeout. A request without the scope `accipiter:background` that carries `allow_background = true` runs as if it did not carry it.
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
[jobs]                                # optional: without it, no jobs (JOB-1.6)
encryption_key = "secret:accipiter_jobs_key"   # required with the section (JOB-1.4a)
result_ttl_seconds = 86400
max_concurrent_per_user = 4
max_stored_bytes_per_user = "20GB"     # required with the section
max_stored_bytes_total = "400GB"       # required with the section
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

Out of these ranges a value is `value not allowed`: `result_ttl_seconds` and
`jobs.exports.file_ttl_seconds` 60 to 604 800; `max_concurrent_per_user` 1 to 100;
`max_stored_bytes_per_user` not above `max_stored_bytes_total`, and this one not above 80 % of
`storage.work.max_bytes` less `cache.shared.max_bytes`; `requeue_on_interruption` 0 to 5;
`status_wait_max_seconds` 1 to 60; the maximums of `[jobs.exports]` not above those of the lane
`background`; `max_page_rows` 1 to 100 000; `idle_ttl_seconds` 60 to `max_ttl_seconds`; and
`max_ttl_seconds` up to `result_ttl_seconds`.

| Code | Rule | Class |
|---|---|---|
| `ACC_JOB_NOT_ENABLED` | JOB-1.6 | `not_implemented` |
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
| 16 | Each route of a job, without `[jobs]` | `ACC_JOB_NOT_ENABLED` on creating; the others, as nonexistent | JOB-1.6 |
| 17 | Two replicas with one job queued, many times | It runs once each time | JOB-2.2a |
| 18 | A user with 20 jobs queued, and then another with one | The second runs in the next free process | JOB-2.2a |
| 19 | The running replica is frozen for two minutes, and then goes on | The job runs again in another; the first stores nothing | JOB-2.3a |
| 20 | Collecting a job that runs, and one that failed | `ACC_JOB_NOT_READY`; the error of the job | JOB-3.3a |
| 21 | Two parts of a stored result exchanged | `ACC_JOB_RESULT_CORRUPT` or a cut delivery; never a receipt | JOB-1.4a, JOB-3.6 |
| 22 | The timeout after the first byte left, with `allow_background` | The delivery is cut; no job | JOB-4.3a |
| 23 | Every object of the work place read from outside after a job | No identity, no value and no text of the request | JOB-1.4a |
