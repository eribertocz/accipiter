# DuckDB executor: worker processes

## Purpose

Why DuckDB runs in processes separate from the main process, what a worker process receives and
what happens when one is lost.

## Depends on

[`duckdb.md`](duckdb.md), [`../behavior/limits/lanes-and-fairness.md`](../behavior/limits/lanes-and-fairness.md).

## EXD-1 Processes

- **EXD-1.1.** DuckDB runs in worker processes separate from the main process. The main process MUST NOT execute data queries inside itself, except in single-process mode (EXD-1.6).
- **EXD-1.2.** Each worker process has its own DuckDB instance and executes one query at a time.
- **EXD-1.3.** A worker process receives from the main process only: the SQL of the plan, its typed parameters, the effective limits and the data publication it must read. It MUST NOT receive the token, the identity, the security context or the original request.
- **EXD-1.4.** The channel between the main process and the worker processes is local to the machine and MUST NOT be reachable from the network. Results travel through it as Arrow batches.
- **EXD-1.5.** If a worker process ends unexpectedly, the main process MUST: fail the request in progress with `ACC_EXD_WORKER_LOST`, start a new process and record an alarm. The request MUST NOT be retried automatically **[Default]**: a query that brings a process down would bring it down again.
- **EXD-1.6.** **Single-process mode.** With `executors.duckdb.mode = "in_process"`, the engine runs inside the main process. It is allowed only with an `environment` other than `production`, unless `allow_in_process_in_production = true` is also declared. The other rules of the executor apply the same.
- **EXD-1.7.** A worker process that exceeds a configurable number of queries or a maximum lifetime is replaced by a new one when it becomes free.

## Fields, configuration and codes

| Code | Rule | Class |
|---|---|---|
| `ACC_EXD_WORKER_LOST` | EXD-1.5 | `internal` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A worker process is killed during a query | `ACC_EXD_WORKER_LOST`; the main process continues; another starts | EXD-1.5 |
| 2 | Inspection of what a worker process receives | No token and no identity | EXD-1.3 |
| 3 | A connection to the internal channel from another machine | Impossible | EXD-1.4 |
