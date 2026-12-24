# Limits: per data store and circuit breaker

## Purpose

How Accipiter protects a data store from too many simultaneous queries, and how it stops sending
queries to one that keeps failing.

## Depends on

[`lanes-and-fairness.md`](lanes-and-fairness.md), [`../../executors/duckdb.md`](../../executors/duckdb.md) (EXD-6.7), [`../cache.md`](../cache.md).

## LIM-9 Limits per data store and circuit breaker

- **LIM-9.1.** Each source declares a maximum of simultaneous queries. The total of worker processes that may read it at once does not exceed it: `max_concurrent_queries` of `[executors.duckdb.sources.<name>]`, from 1, optional; absent, the limit is the number of worker processes. A request whose source is at its maximum waits in the queue of its lane, and a turn passes over it to the first of the ring that can run, so that a busy source delays nobody who reads another.
- **LIM-9.2.** **Circuit breaker, per source.** After 5 consecutive failures of the source (`ACC_EXD_SOURCE_UNAVAILABLE`) **[Default]**, Accipiter stops sending it queries and answers `ACC_LIM_SOURCE_CIRCUIT_OPEN` at once, also to what was queued for it. The failures are counted by each replica, for each source, over every lane; one success sets the count to zero. `retry_after_seconds` is the time until the next probe, rounded up and never below 1.
- **LIM-9.3.** With the circuit breaker open, every 10 seconds **[Default]** one probe query is let through. If it succeeds, the circuit breaker closes. The probe is the first request that comes once the 10 seconds passed, never a query that nobody asked for; while it runs, the others are still answered at once. If it fails as in LIM-9.2, another 10 seconds begin. If it ends in an error of LIM-9.4, the source answered, and it counts as a success. If it is cancelled, the next request is the probe.
- **LIM-9.4.** Errors of a specific query (limits, Menura errors, cancellations) do not count as failures of the source.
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
