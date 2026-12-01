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
| An operation or administration function, with `accipiter:operate` or `accipiter:admin` | `emergency` |
| Warming | `warm` |
| A background job or an export | `background` |
| An issuer with `user_type = external` | `external` |
| A `machine` identity, or a request through the MCP door | `agents` |
| Everything else | The lane of the issuer (`screen` by default) |

- **LIM-2.3.** The client does not choose its lane.
- **LIM-2.4.** Each lane declares: number of worker processes; memory, threads and temporary disk per process; timeout; maximum of rows and of bytes of the result; length of the queue; and maximum wait in the queue.
- **LIM-2.5.** **Guaranteed minimum.** The worker processes of a lane are its own. A lane MUST NOT use the processes of another **[Default: no borrowing between lanes in the MVP; it is simpler and more predictable]**. No lane can therefore leave another without capacity.
- **LIM-2.6.** At start-up, Accipiter checks that the sum of the memory of all worker processes, plus the reserve of the main process, does not exceed `total_memory_budget`. If it does, Accipiter does not start.
- **LIM-2.7.** **Emergency lane.** Operation and administration functions (seeing the status, cancelling, purging, reading alarms) are served by the main process with reserved capacity, and do not queue behind any other lane. They must answer even when every other lane is full.

## LIM-3 Where each limit applies

- **LIM-3.1.** **At stage 3 (limit),** before pinning and compiling: requests per minute and simultaneous requests of the user, and daily quota.
- **LIM-3.2.** **At stage 7 (execute),** only if there was no cache hit: a turn in the queue of the lane and the assignment of a worker process.
- **LIM-3.3.** A cache hit counts toward requests per minute, but takes no execution turn and consumes no daily quota.
- **LIM-3.4.** A request that shares an execution in progress (REC-9) takes no other worker process.

## LIM-5 The queue and fairness

- **LIM-5.1.** Each lane has a queue with a maximum length. If it is full, the request is rejected at once with `ACC_LIM_QUEUE_FULL`.
- **LIM-5.2.** A request that exceeds the maximum wait in the queue is withdrawn with `ACC_LIM_QUEUE_TIMEOUT`.
- **LIM-5.3.** **Fair queuing.** Within a lane, turns alternate among users: the oldest request of the user who has waited longest without a turn is served. A user with a hundred requests queued does not delay one who has a single request.
- **LIM-5.4.** Within one user, requests are served in order of arrival.
- **LIM-5.5.** Among the free processes of the lane, one already prepared for the publication the request needs is preferred (EXD-4.8).
- **LIM-5.6.** Time in the queue does not count toward the execution timeout.

## LIM-7 Slow clients

- **LIM-7.1.** A slow client MUST NOT hold a worker process. If the client receives more slowly than the data store produces, the result is kept in a temporary spool and the process is free when the query ends.
- **LIM-7.2.** The temporary spool is encrypted, is capped at the maximum result bytes of the lane, and is deleted when the request ends, successfully or not.
- **LIM-7.3.** If the client receives no data for 60 seconds **[Default]**, the request is cancelled.

## LIM-8 Cancellation and disconnection

- **LIM-8.1.** Each user can cancel their requests. With `accipiter:operate` any request can be cancelled.
- **LIM-8.2.** Cancelling a queued request withdraws it from the queue. Cancelling one in execution follows EXD-6.3.
- **LIM-8.3.** Disconnection of the client cancels the request (REC-12.1), except for background jobs.

## LIM-10 Overload of the main process

- **LIM-10.1.** The main process has a maximum of requests in progress. Over it, it answers `ACC_LIM_OVERLOADED` at once, validating nothing but the size of the request.
- **LIM-10.2.** That maximum always leaves capacity reserved for the emergency lane and for the health checks.

## LIM-11 Visibility

- **LIM-11.1.** Each user can read their own limits and their current consumption: requests per minute, simultaneous requests, remaining quota and limits of their lane (function "capabilities", DIS-7).
- **LIM-11.2.** The status of a queued request states its approximate position.
- **LIM-11.3.** A user MUST NOT see the consumption, the requests or the position of another user.
- **LIM-11.4.** With `accipiter:operate` the status of every lane is visible: busy processes, length of the queues, requests in progress and circuit breakers.

## Fields, configuration and codes

Default values **[Default]**:

```toml
[limits]
total_memory_budget = "48GB"          # mandatory
main_process_reserve = "4GB"
max_in_flight_requests = 2000
slow_client_idle_seconds = 60

[limits.defaults]                     # all mandatory
timeout_seconds = 30
max_rows = 1000000
max_result_bytes = "512MB"
requests_per_minute = 120
concurrent_requests = 8
workers = 4                           # the single lane of 0.3.0 (RDM-4.3)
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

[limits.lanes.background]
workers = 2
worker_memory = "6GB"
worker_threads = 4
worker_temp = "32GB"
timeout_seconds = 3600
max_rows = 100000000
max_result_bytes = "8GB"
queue_length = 200
queue_wait_seconds = 3600

[limits.lanes.warm]
workers = 1
worker_memory = "4GB"
worker_threads = 2
worker_temp = "8GB"
timeout_seconds = 600
queue_length = 1000
queue_wait_seconds = 7200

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
| 3 | The `background` lane full of long jobs | Requests of `screen` are not delayed | LIM-2.5 |
| 4 | The `screen` lane saturated | Jobs of `background` keep advancing | LIM-2.5 |
| 5 | Every lane full | An operator can see the status and cancel | LIM-2.7 |
| 6 | The sum of memory greater than the budget | Accipiter does not start | LIM-2.6 |
| 7 | One user with 100 requests queued and another with 1 | That of the second is served after, at most, one turn of the first | LIM-5.3 |
| 8 | A full queue | `ACC_LIM_QUEUE_FULL` in under 50 ms | LIM-5.1 |
| 9 | A wait in the queue above the maximum | `ACC_LIM_QUEUE_TIMEOUT` | LIM-5.2 |
| 10 | An external user through the API door | Lane `external` | LIM-2.2 |
| 11 | An employee through the MCP door | Lane `agents` | LIM-2.2 |
| 12 | A client that reads a large result at 1 KB/s | The worker process is free when the query ends | LIM-7.1 |
| 13 | A client that stops reading | Cancelled at 60 s; temporary spool deleted | LIM-7.2, LIM-7.3 |
| 14 | A user requests the status of a request of another user | The same as nonexistent | LIM-11.3 |
| 15 | Cancelling a request of another user without `accipiter:operate` | The same as nonexistent | LIM-8.1 |
| 16 | More requests in progress than the maximum of the main process | `ACC_LIM_OVERLOADED`; `/healthz` keeps answering | LIM-10 |
| 17 | The `screen` lane saturated and jobs queued | The jobs advance | LIM-2.5 |
