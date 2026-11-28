# Jobs: check and estimate

## Purpose

How a client learns, before running a request, whether it is valid and how costly it is. It is
kept with the jobs because it decides when a job is the better choice.

## Depends on

[`background.md`](background.md), [`../request-path.md`](../request-path.md) (REC-6.7), [`../../executors/duckdb.md`](../../executors/duckdb.md) (EXD-7.2).

## JOB-7 Check and estimate

- **JOB-7.1.** It goes through stages 1 to 5 and executes nothing (REC-6.7). It requires `accipiter:query`.
- **JOB-7.2.** It returns: whether the request is valid (or the Menura diagnostics); the cost class (`light`, `medium`, `heavy` or `unknown`); whether the result is already in the cache; and, when the engine allows it, approximate rows and bytes.
- **JOB-7.3.** Every estimated figure is delivered marked as approximate. If the engine offers no reliable estimate, the class is `unknown`; Accipiter MUST NOT invent one.
- **JOB-7.4.** It MUST NOT reveal the SQL, the plan of the engine or data.
- **JOB-7.5.** It counts toward requests per minute, and consumes no daily quota.

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | Checking an invalid request | Menura diagnostics; nothing executed | JOB-7.2 |
| 2 | Checking, with no estimate available | Class `unknown` | JOB-7.3 |
| 3 | The response of a check | No SQL and no plan of the engine | JOB-7.4 |
