# Limits: per data store and circuit breaker

## Purpose

How Accipiter protects a data store from too many simultaneous queries, and how it stops sending
queries to one that keeps failing.

## Depends on

[`lanes-and-fairness.md`](lanes-and-fairness.md), [`../../executors/duckdb.md`](../../executors/duckdb.md) (EXD-6.7), [`../cache.md`](../cache.md).

## LIM-9 Limits per data store and circuit breaker

- **LIM-9.1.** Each source declares a maximum of simultaneous queries. The total of worker processes that may read it at once does not exceed it: `max_concurrent_queries` of `[executors.duckdb.sources.<name>]`, from 1, optional; absent, the limit is the number of worker processes. It is of each replica, like the worker processes. A request that needs a source at its maximum waits in the queue of its lane and keeps its place in the ring; the turn goes to the first request that can run, in the order of LIM-5.3 and LIM-5.4, so that a busy source delays nobody who reads another. A place of a source that is freed goes to the lanes that wait for it in rotation, so that no lane keeps it for itself.
- **LIM-9.1a.** **The sources of a query.** A query needs every source its plan reads (EXD-4.1, EXD-4.11): those its tables name and, when `cache_key.data_versions` is `null`, always the plan's own `data_source` too, because a relation scanned without columns is in no list of such a plan (EXD-4.1a). Another source read only without columns by such a plan stays unknown, and is not counted: a known limit. It runs only when all of them are below their maximum and none has its circuit breaker open, and it counts in each one while it runs. A failure counts only for the source that failed, which the executor reports; the answer never names it. When the engine does not tell which of several sources failed, the failure counts for none of them. Here and in LIM-9.6 and LIM-11.4a a source is named by its key in `executors.duckdb.sources` or, when it has no entry there, by the name the plan gives it.
- **LIM-9.2.** **Circuit breaker, per source.** After 5 consecutive failures of the source (`ACC_EXD_SOURCE_UNAVAILABLE`) **[Default]**, Accipiter stops sending it queries and answers `ACC_LIM_SOURCE_CIRCUIT_OPEN` at once, also to what was queued for it. The failures are counted by each replica, for each source, over every lane; one success sets the count to zero. `retry_after_seconds` is the time until the next probe, rounded up and never below 1.
- **LIM-9.3.** With the circuit breaker open, every 10 seconds **[Default]** one probe query is let through. If it succeeds, the circuit breaker closes. The probe is the first request that takes a worker process once the 10 seconds passed, never a query that nobody asked for; until it does, one request at a time is let into the queue, and the others are still answered at once. The circuit breaker closes when the source answered: it gave data, or an error of the query itself (a Menura error, or one the engine gives after reading). If it fails as in LIM-9.2, another 10 seconds begin. Any other end tells nothing of the source (an error of the queue, a timeout before any data, a cancellation, a lost worker process, a version that expired): the circuit breaker stays open and the next request is the probe. A query that began before the opening and succeeds also closes it.
- **LIM-9.4.** Errors of a specific query (limits, Menura errors, cancellations) do not count as failures of the source. Neither does an `ACC_EXD_SOURCE_UNAVAILABLE` decided from the publication and the configuration without asking the source (no table for a relation, a name that cannot be read, a missing key): one badly published table refuses only the queries that need it, and tells nothing of its source (LIM-9.3).
- **LIM-9.5.** **The cache keeps serving.** With a source down or the circuit breaker open, requests whose result is in the cache are served normally: the cache lookup comes before execution, and the result corresponds to exact versions.
- **LIM-9.6.** Opening and closing the circuit breaker are recorded as `system` events and produce an alarm: `asked.action` is `source_circuit_opened` or `source_circuit_closed`, and `asked.target` the name of the source, as in the configuration. The alarm `source_circuit_open` opens with the first circuit breaker of the replica that opens and closes when none is left open (OPS-5.7). If the record cannot be written, the circuit breaker opens or closes all the same.

## Fields, configuration and codes

| Code | Rule | Class |
|---|---|---|
| `ACC_LIM_SOURCE_CIRCUIT_OPEN` | LIM-9.2 | `unavailable` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A source down: 5 consecutive failures | Circuit breaker open; immediate response | LIM-9.2 |
| 2 | A source down and the result in the cache | Delivered normally | LIM-9.5 |
| 3 | The source recovers | The probe query closes the circuit breaker | LIM-9.3 |
| 4 | Ten queries with a Menura error in a row | The circuit breaker does not open | LIM-9.4 |
| 5 | Ten simultaneous requests at the moment of the probe | One reaches the source; nine receive `ACC_LIM_SOURCE_CIRCUIT_OPEN` | LIM-9.3 |
| 6 | A source down, and another that answers | Only the queries to the first are refused | LIM-9.2 |
| 7 | `max_concurrent_queries = 1`, one long query to that source and one free process | A second query to it waits; one to another source runs at once | LIM-9.1 |
| 8 | A circuit breaker that opens and closes | Two `system` records with the name of the source; the alarm opens and closes | LIM-9.6 |
| 9 | A source with `max_concurrent_queries = 1`; two queries that only count the rows of one of its `live` tables, at once | The second waits for the first | LIM-9.1a |
| 10 | Ten queries in a row that need a relation the publication has no table for | Each ends with `ACC_EXD_SOURCE_UNAVAILABLE`; the circuit breaker does not open | LIM-9.4 |
| 11 | Two sources with a maximum, 1 and 10; a lane whose request needs both and that goes on using the second; another lane that always waits for the first | Both lanes get their turn at the first | LIM-9.1 |
