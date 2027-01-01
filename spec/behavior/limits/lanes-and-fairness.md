# Limits: lanes and fairness

## Purpose

How requests are separated into six lanes so that no kind of work delays another, how turns are
shared fairly among users inside a lane, and how slow clients, overload and cancellation are
handled.

## Depends on

[`basic.md`](basic.md) (LIM-1, LIM-4, LIM-6), [`circuit-breaker.md`](circuit-breaker.md) (LIM-9), [`../request-path.md`](../request-path.md) (REC-9, REC-12.1), [`../../executors/duckdb.md`](../../executors/duckdb.md) (EXD-4.8, EXD-6.3), [`../discover/values-and-freshness.md`](../discover/values-and-freshness.md) (DIS-7).

## LIM-2 Lanes

- **LIM-2.1.** There are six lanes: `emergency`, `screen`, `external`, `agents`, `background` and `warm`.
- **LIM-2.2.** The lane of a request is decided so, in order:

| Condition | Lane |
|---|---|
| An operation, administration or audit function, with `accipiter:operate`, `accipiter:admin` or `accipiter:audit` (LIM-2.7) | `emergency` |
| Warming | `warm` |
| A background job or an export | `background` |
| An issuer with `user_type = external` | `external` |
| A `machine` identity, a client in `agent_clients` of its issuer (LIM-2.2a), or a request through the MCP door | `agents` |
| Everything else | The lane of the issuer (`screen` by default) |

- **LIM-2.2a.** **The assistants of a person (`agent_clients`).** An issuer that is not `external` MAY declare `agent_clients`, a list of `client_id` values. A token of a person whose `client_id`, read as in IDN-8.3, is in that list goes to the lane `agents`, so that an assistant that asks a lot does not delay the screens of the same company (#505, REQ-3.8). It changes the lane and nothing else: the identity is still that person, and neither the permissions, the cache key nor the result depend on it. The audit record already names the client as the actor (IDN-8.2). A token without `client_id` is not in the list. In an `external` issuer the key is `value not allowed`, because its requests have a lane of their own.
- **LIM-2.2b.** **The lane of an issuer.** `lane` of an issuer is `screen`, `external` or `agents`; any other value is `value not allowed`. The other three lanes belong to a kind of work, not to an issuer.
- **LIM-2.3.** The client does not choose its lane.
- **LIM-2.4.** Each lane declares: number of worker processes; memory, threads and temporary disk per process; timeout; maximum of rows and of bytes of the result; length of the queue; and maximum wait in the queue.
- **LIM-2.4a.** **What a lane does not declare.** Every key of `[limits.lanes.<lane>]` is optional. An absent `timeout_seconds`, `max_rows`, `max_result_bytes`, `requests_per_minute`, `concurrent_requests`, `worker_memory`, `worker_threads` or `worker_temp` is the one of `[limits.defaults]` (LIM-1.1). An absent `workers` is the one of `[limits.defaults]` in `screen` and 1 in any other lane. `daily_quota_seconds` has no default: absent, there is no quota. The queue has the defaults of the table "Defaults of the queue". A configuration of 0.8.0 that declares none of the keys that 0.8.0 accepted without reading them therefore starts in 0.9.0 without a change, and its lane `screen` is the single lane it had. Those keys are `total_memory_budget`, `main_process_reserve`, `max_in_flight_requests` and `slow_client_idle_seconds` of `[limits]`, `deployment.expected_replicas` and `lane` of an issuer: 0.9.0 reads them, and a value that it does not allow is a problem of the configuration.
- **LIM-2.4b.** **Lanes of a kind of work.** From 0.11.0 `[limits.lanes.background]` and `[limits.lanes.warm]` are read; before, they were `not yet available` (ADM-2.12). `requests_per_minute` and `concurrent_requests` are `value not allowed` in both: jobs count in the lane of their caller (JOB-2.2b), and warming has no user. There is no `[limits.lanes.emergency]` in any version: the key is unknown, because that lane has no worker process (LIM-2.7).
- **LIM-2.5.** **Guaranteed minimum.** The worker processes of a lane are its own. A lane MUST NOT use the processes of another **[Default: no borrowing between lanes in the MVP; it is simpler and more predictable]**. No lane can therefore leave another without capacity. The one thing that lanes share is the maximum of a source, when somebody declares it (LIM-9.1).
- **LIM-2.5a.** **A lane that nothing can use costs nothing.** `external` starts its processes only when an issuer has `user_type = external` or `lane = external`; `agents`, only when an issuer has `user_type = machine`, `lane = agents`, `machine_clients` or `agent_clients`, or when the MCP door is turned on; `screen` always does. `background` starts them only with the section `[jobs]` (JOB-1.6), and `warm` only with its own table and the cache turned on (JOB-8.1b). An issuer whose requests all go to `external` (LIM-2.2) starts no other lane, whatever else it declares. A lane that starts no process does not count in LIM-2.6. An installation on one computer with a single issuer of employees thus runs the same processes as before the lanes. A reload (0.12.0) that would make a lane start or stop its processes needs a restart, as their number does (ADM-2.6), and is refused with that reason.
- **LIM-2.6.** At start-up, Accipiter checks that the sum of the memory of all worker processes, plus the reserve of the main process, does not exceed `total_memory_budget`. If it does, Accipiter does not start, with `ACC_LIM_MEMORY_BUDGET`; `accipiter check` makes the same check and reports it in the same way as `ACC_OPS_SEALS_NOT_SEPARATE`. `main_process_reserve` (1 GB **[Default]**) is what the main process takes besides the cache, whose `cache.memory.max_bytes` is added to the sum when the cache is on. `total_memory_budget` is optional: without it nothing is compared, and one `info` line at start gives the sum, so that whoever installs can compare it with the memory of the computer.
- **LIM-2.7.** **Emergency lane.** Operation and administration functions (seeing the status, cancelling, purging, reading alarms) are served by the main process with reserved capacity, and do not queue behind any other lane. They must answer even when every other lane is full. **[Default]** 64 of them run at once; one more answers `ACC_LIM_OVERLOADED` with `retry_after_seconds` of 1, and because its identity is already known it leaves its audit record, unlike the refusal of LIM-10.1. They are the routes under `/v1/admin/`, and `DELETE /v1/requests/{id}` of a request of another user. Until its token is validated a request to those routes counts in `max_in_flight_requests`, and only an identity with `accipiter:operate`, `accipiter:admin` or `accipiter:audit` takes one of the 64: nobody without those scopes can fill them. Cancelling one's own request is served in the main process too, in the lane of its user, and takes neither a turn nor a place among the simultaneous requests, so that a user who is at their maximum can still cancel. The limits per user of the lane `emergency` are those of `[limits.defaults]`; it has no quota.

## LIM-3 Where each limit applies

- **LIM-3.1.** **At stage 3 (limit),** before pinning and compiling: requests per minute, simultaneous requests and daily quota of the user, checked in that order: the first that is exceeded answers. A request that any of the three rejects does not count in the requests per minute (LIM-4.2).
- **LIM-3.2.** **At stage 7 (execute),** only if there was no cache hit: a turn in the queue of the lane and the assignment of a worker process.
- **LIM-3.3.** A cache hit counts toward requests per minute, but takes no execution turn and consumes no daily quota.
- **LIM-3.4.** A request that shares an execution in progress (REC-9) takes no other worker process.
- **LIM-3.4a.** **A queued request looks again.** An execution can be shared from the moment a worker process takes it, never while it is queued (REC-9.1): a request never waits in the queue of another lane nor receives its queue error. When its own turn comes, a queued request looks first for its result in the cache and for an execution to share, and if it finds one the turn goes to the next.

## LIM-5 The queue and fairness

- **LIM-5.1.** Each lane has a queue with a maximum length. If it is full, the request is rejected at once with `ACC_LIM_QUEUE_FULL`. The queue holds only what waits: a request that can run at once (a free process of its lane, its sources available, and nobody waiting who could also run) takes the process and never enters the queue, however full it is.
- **LIM-5.2.** A request that exceeds the maximum wait in the queue is withdrawn with `ACC_LIM_QUEUE_TIMEOUT`. The `retry_after_seconds` of this code and of `ACC_LIM_QUEUE_FULL` is `queue_wait_seconds` of the lane, never above 60 **[Default]**: in that time the whole queue has been served or withdrawn.
- **LIM-5.3.** **Fair queuing.** Within a lane, turns alternate among users. The users with something queued are in a ring, in the order in which they joined it; each turn serves the oldest request of the first user of the ring, who then goes to its end, or leaves it if nothing of theirs is queued. A user who queues again joins at the end. A user with a hundred requests queued does not delay one who has a single request, and with `n` users waiting nobody waits more than `n` turns for the next of their own. A user is the identity (LIM-4.1), and an assistant (LIM-2.2a) counts in its lane as its person.
- **LIM-5.4.** Within one user, requests are served in order of arrival; one that waits for a busy source (LIM-9.1) does not hold back the later ones that read others.
- **LIM-5.5.** Among the free processes of the lane, one already prepared for the publication the request needs is preferred (EXD-4.8).
- **LIM-5.6.** Time in the queue does not count toward the execution timeout.

## LIM-7 Slow clients

- **LIM-7.1.** A slow client MUST NOT hold a worker process. If the client receives more slowly than the data store produces, the result is kept in a temporary spool and the process is free when the query ends. While the client keeps up, nothing is written to disk; from the first batch it does not take in time, that one and the following go to the spool in order, and the main process holds in memory, for each request, at most the margin of API-3.5 and the few batches in flight between the worker process and the client, never an amount that grows with the result. "In time" is counted for the whole request: its execution waits for its client 250 milliseconds **[Default]**, plus 1 millisecond for each 32 KiB already handed over, and no more. A result in `json` is complete before it is sent (API-3.9), and one from the cache holds no process: the spool is only for a streamed delivery.
- **LIM-7.2.** The temporary spool is encrypted, is capped at the maximum result bytes of the lane, and is deleted when the request ends, successfully or not. The bytes that count for that cap are those of LIM-6.2, so an execution is cancelled with `ACC_LIM_RESULT_BYTES` before its spool could pass it; what the format and the encryption add counts only in `storage.local_temp.max_bytes`.
- **LIM-7.2a.** **Where and how.** A spool is a file under `storage.local_temp.path`, in the directory `spool/<process id>/` of the main process that writes it, private like those of the worker processes (EXD-3.5). It is encrypted in parts with AES-256-GCM under a key drawn for that spool, which lives only in memory: what a stopped replica leaves behind can be read by nobody. At start-up a replica deletes the spool directories of processes that no longer run and leaves those of live ones, as EXD-3.5a does, because replicas may share `storage.local_temp`. All the spools of a replica together count in `storage.local_temp.max_bytes`. When a spool cannot be written, the request ends with `ACC_OPS_STORAGE_FULL` if there is no room, and with `ACC_OPS_STORAGE_UNAVAILABLE` otherwise, as REC-11.6 states once data left; it never goes on by holding the process.
- **LIM-7.3.** If the client receives no data for 60 seconds **[Default]**, the request is cancelled with `ACC_LIM_SLOW_CLIENT`, by `limit` (AUD-3.5b). The time runs only while there are bytes to send that the client does not take, never while Accipiter waits for the data store, and starts again with every byte taken. It holds for every answer with data, one from the cache included. An answer that was complete before its first byte left (API-3.5, API-3.9) has already ended, with its record and its receipt, so a client that stops taking it only has its connection closed, or, when the connection serves other requests over HTTP/2, that answer alone ends: its place (LIM-10.1), its count (LIM-4.3) and its memory are given back, and if the memory cannot be while the connection lives, the connection is closed after 60 seconds more; a streamed one ends well only once its client took every batch. What a client takes is what its system announces: one that announces its reads rarely can look stopped although it reads very slowly, and Accipiter cannot tell the two apart. `slow_client_idle_seconds` goes from 5 to 600; another value is `value not allowed`.

## LIM-8 Cancellation and disconnection

- **LIM-8.1.** Each user can cancel their requests. With `accipiter:operate` any request can be cancelled.
- **LIM-8.2.** Cancelling a queued request withdraws it from the queue. Cancelling one in execution follows EXD-6.3.
- **LIM-8.3.** Disconnection of the client cancels the request (REC-12.1), except for background jobs.

## LIM-10 Overload of the main process

- **LIM-10.1.** The main process has a maximum of requests in progress. `max_in_flight_requests`, 2000 **[Default]**. Over it, it answers `ACC_LIM_OVERLOADED` at once, validating nothing but the size of the request. A request is in progress from its headers to the last byte of its answer. The answer is 503 with `retry_after_seconds` of 1 **[Default]**. It comes before stage 1, so nobody has been identified: it leaves no audit record (the exception of REC-11.1), as a connection refused by API-2.12 leaves none. Its `request_id` is drawn like any other (REC-3.1), and it is counted in `accipiter_requests_total` with `lane = "none"`.
- **LIM-10.2.** That maximum always leaves capacity reserved for the emergency lane and for the health checks. `max_in_flight_requests` never refuses `/healthz` nor `/readyz`, and keeps 64 **[Default]** more places for the requests to the routes of LIM-2.7 whose token is not validated yet; the identification brake (IDN-11.7) stops whoever fills them with bad tokens. `max_in_flight_requests` goes from 16 to 100000; another value is `value not allowed`.

## LIM-11 Visibility

- **LIM-11.1.** Each user can read their own limits and their current consumption: requests per minute, simultaneous requests, remaining quota and limits of their lane (function "capabilities", DIS-7). `limits` gains `daily_quota_seconds`, `null` without a quota, and the member `usage` holds `requests_last_minute` and `concurrent_requests`, of the replica that answers, and `quota_seconds_used`, `null` without a quota. The numbers do not count the request that asks. The limits per user are those of the share of the replica (LIM-4.5), because those are what the user meets.
- **LIM-11.2.** The status of a queued request states its approximate position: how many turns of the ring (LIM-5.3) are given before its own, plus 1, if nobody else comes.
- **LIM-11.3.** A user MUST NOT see the consumption, the requests or the position of another user.
- **LIM-11.4.** With `accipiter:operate` the status of every lane is visible: busy processes, length of the queues, requests in progress and circuit breakers.
- **LIM-11.4a.** **Where, in 0.9.0.** `GET /v1/admin/status` arrives in 0.9.0 with these members: `accipiter_version`; `chain_id` of the replica that answers (AUD-3.5), because everything below is of that replica alone; `lanes`, one entry for each lane that has processes, in the order of LIM-2.1, with `lane`, `workers`, `busy`, `queued`, `queue_length` and `in_progress`; `main_process`, with `in_progress` and `max_in_flight_requests`; `memory`, with `declared_bytes` (the sum of LIM-2.6) and `budget_bytes`, `null` when none is declared; and `circuit_breakers`, one entry for each source, sorted by name, with `source`, `open` and `retry_after_seconds`, `null` when it is closed. It names no user. The rest of ADM-6.1 arrives in 0.12.0 as more members.

## Fields, configuration and codes

Defaults of the queue **[Default]**; every other default is stated in LIM-2.4a, LIM-2.6, LIM-7.3 and LIM-10.1:

| Lane | `queue_length` | `queue_wait_seconds` |
|---|---|---|
| `screen` | 60 | 10 |
| `external` | 20 | 5 |
| `agents` | 40 | 10 |
| `background` | 200 | 3600 |
| `warm` | 1000 | 7200 |

An example for a server of 96 GB that serves a company, its partners and its assistants. The tables `background` and `warm` are those of 0.11.0 (LIM-2.4b):

```toml
[limits]
total_memory_budget = "64GB"          # optional (LIM-2.6)
main_process_reserve = "4GB"
max_in_flight_requests = 2000
slow_client_idle_seconds = 60

[limits.defaults]                     # what a lane does not declare (LIM-2.4a)
timeout_seconds = 30
max_rows = 1000000
max_result_bytes = "512MB"
requests_per_minute = 120
concurrent_requests = 8
workers = 4                           # of the lane screen, when it declares none
worker_memory = "4GB"
worker_threads = 4
worker_temp = "8GB"

[limits.lanes.screen]
workers = 6
worker_memory = "4GB"
worker_threads = 4
worker_temp = "8GB"
timeout_seconds = 30
queue_length = 60
queue_wait_seconds = 10

[limits.lanes.external]
workers = 2
worker_memory = "2GB"
worker_threads = 2
worker_temp = "4GB"
timeout_seconds = 20
max_rows = 100000
requests_per_minute = 60
concurrent_requests = 4
daily_quota_seconds = 600
queue_length = 20
queue_wait_seconds = 5

[limits.lanes.agents]
workers = 2
worker_memory = "2GB"
worker_threads = 2
worker_temp = "4GB"
timeout_seconds = 30
max_rows = 100000
daily_quota_seconds = 1800
queue_length = 40
queue_wait_seconds = 10

[limits.lanes.background]              # from 0.11.0
workers = 2
worker_memory = "6GB"
worker_threads = 4
worker_temp = "32GB"
timeout_seconds = 3600
max_rows = 100000000
max_result_bytes = "8GB"
queue_length = 200
queue_wait_seconds = 3600

[limits.lanes.warm]                    # from 0.11.0
workers = 1
worker_memory = "4GB"
worker_threads = 2
worker_temp = "8GB"
timeout_seconds = 600
queue_length = 1000
queue_wait_seconds = 7200

[[limits.overrides]]                  # LIM-4.6
issuer = "partners"
subject = "7c1f"                      # optional: without it, every user of the issuer
lane = "external"                     # optional: without it, every lane
requests_per_minute = 300
concurrent_requests = 10
daily_quota_seconds = 3600

[limits.circuit_breaker]
failures_to_open = 5
probe_interval_seconds = 10
```

| Code | Rule | Class |
|---|---|---|
| `ACC_LIM_QUEUE_FULL` | LIM-5.1 | `rate_limited` |
| `ACC_LIM_QUEUE_TIMEOUT` | LIM-5.2 | `rate_limited` |
| `ACC_LIM_SLOW_CLIENT` | LIM-7.3 | `cancelled` |
| `ACC_LIM_OVERLOADED` | LIM-10.1 | `unavailable` |
| `ACC_LIM_MEMORY_BUDGET` | LIM-2.6 | Does not start |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A rejection by a limit | Neither Menura nor the data store was called | LIM-3.1 |
| 2 | The same request repeated, served from the cache | Consumes no daily quota and no worker process | LIM-3.3 |
| 3 | From 0.11.0: the `background` lane full of long jobs | Requests of `screen` are not delayed | LIM-2.5 |
| 4 | From 0.11.0: the `screen` lane saturated | Jobs of `background` keep advancing | LIM-2.5 |
| 5 | Every lane full | An operator can see the status and cancel | LIM-2.7 |
| 6 | The sum of memory greater than the budget | Accipiter does not start | LIM-2.6 |
| 7 | One user with 100 requests queued and another with 1 | That of the second is served after, at most, one turn of the first | LIM-5.3 |
| 8 | A full queue | `ACC_LIM_QUEUE_FULL` in under 50 ms | LIM-5.1 |
| 9 | A wait in the queue above the maximum | `ACC_LIM_QUEUE_TIMEOUT` | LIM-5.2 |
| 10 | An external user through the API door | Lane `external` | LIM-2.2 |
| 11 | From 0.10.0: an employee through the MCP door | Lane `agents` | LIM-2.2 |
| 12 | A client that reads a large result at 1 KB/s | The worker process is free when the query ends | LIM-7.1 |
| 13 | A client that stops reading | Cancelled at 60 s; temporary spool deleted | LIM-7.2, LIM-7.3 |
| 14 | A user requests the status of a request of another user | The same as nonexistent | LIM-11.3 |
| 15 | Cancelling a request of another user without `accipiter:operate` | The same as nonexistent | LIM-8.1 |
| 16 | More requests in progress than the maximum of the main process | `ACC_LIM_OVERLOADED`; `/healthz` keeps answering | LIM-10 |
| 17 | From 0.11.0: the `screen` lane saturated and jobs queued | The jobs advance | LIM-2.5 |
| 18 | The lane `agents` full of long queries, and one request of `screen` | The request of `screen` never queues, when no source declares a maximum | LIM-2.5 |
| 19 | A person through a client in `agent_clients`, and the same person through another client | Lane `agents` and lane `screen`; same rows, same `cache_key`, same fingerprint | LIM-2.2a |
| 20 | `agent_clients` in an `external` issuer; `lane = "warm"` in an issuer | `value not allowed` in both | LIM-2.2a, LIM-2.2b |
| 21 | A configuration of 0.8.0, with one `internal` issuer and `workers = 2` | Starts; two worker processes, both of `screen` | LIM-2.4a, LIM-2.5a |
| 22 | The same with an `external` issuer that declares no table of its lane | Three worker processes, one of `external` | LIM-2.4a, LIM-2.5a |
| 23 | `[limits.lanes.warm]`; `[limits.lanes.emergency]` | `not yet available`; unknown key | LIM-2.4b |
| 24 | Users A with 3 requests and B with 2, all queued in that order, and one process | A, B, A, B, A | LIM-5.3, LIM-5.4 |
| 25 | A user who queues one request each time the one before ends, against another with 50 queued | The first waits at most one turn of the other for each request | LIM-5.3 |
| 26 | A replica stopped by force while it holds a spool, then started | The file was not readable without its key, and is gone | LIM-7.2a |
| 27 | No room for a spool after 20 MiB were sent | The response ends with an error mark; the status says `ACC_OPS_STORAGE_FULL`; the worker process is free | LIM-7.2a |
| 28 | A query whose data store sends nothing for 70 seconds, with a client that waits | It is not cancelled as a slow client | LIM-7.3 |
| 29 | `GET /v1/admin/status` with `screen` full and two requests queued | `busy` equal to `workers`, `queued` 2; no user is named | LIM-11.4a |
| 30 | `GET /v1/admin/status` without `accipiter:operate` | 403, like any administration function | LIM-11.4 |
| 31 | `GET /v1/capabilities` of two users of the same lane, one of them with 5 requests in the last minute | `usage` of each holds only their own | LIM-11.1, LIM-11.3 |
| 32 | One HTTP/2 connection that takes nothing of a complete answer while it goes on with other requests | The place and the count of that answer are given back, and its memory at the latest after a second period | LIM-7.3, LIM-10.1 |
