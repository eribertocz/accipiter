# Limits: per data store and circuit breaker

## Purpose

How Accipiter protects a data store from too many simultaneous queries, and how it stops sending
queries to one that keeps failing.

## Depends on

[`lanes-and-fairness.md`](lanes-and-fairness.md), [`../../executors/duckdb.md`](../../executors/duckdb.md) (EXD-6.7), [`../cache.md`](../cache.md).

## LIM-9 Limits per data store and circuit breaker

- **LIM-9.1.** Each source declares a maximum of simultaneous queries. The total of worker processes that may read it at once does not exceed it.
- **LIM-9.2.** **Circuit breaker, per source.** After 5 consecutive failures of the source (`ACC_EXD_SOURCE_UNAVAILABLE`) **[Default]**, Accipiter stops sending it queries and answers `ACC_LIM_SOURCE_CIRCUIT_OPEN` at once.
- **LIM-9.3.** With the circuit breaker open, every 10 seconds **[Default]** one probe query is let through. If it succeeds, the circuit breaker closes.
- **LIM-9.4.** Errors of a specific query (limits, Menura errors, cancellations) do not count as failures of the source.
- **LIM-9.5.** **The cache keeps serving.** With a source down or the circuit breaker open, requests whose result is in the cache are served normally: the cache lookup comes before execution, and the result corresponds to exact versions.
- **LIM-9.6.** Opening and closing the circuit breaker are recorded as `system` events and produce an alarm.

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
