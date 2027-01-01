# Jobs: check and estimate

## Purpose

How a client learns, before running a request, whether it is valid and how costly it is. It is
kept with the jobs because it decides when a job is the better choice.

## Depends on

[`background.md`](background.md), [`../request-path.md`](../request-path.md) (REC-6.7), [`../../executors/duckdb.md`](../../executors/duckdb.md) (EXD-7.2).

## JOB-7 Check and estimate

- **JOB-7.1.** It goes through stages 1 to 5 and executes nothing (REC-6.7). It requires `accipiter:query`.
- **JOB-7.2.** It returns: whether the request is valid (or the Menura diagnostics); the cost class (`light`, `medium`, `heavy` or `unknown`); whether the result is already in the cache; and, when the engine allows it, approximate rows and bytes.
- **JOB-7.2a.** **Answer.** `POST /v1/query/check` takes an `accipiter.request` and answers 200 with `{"valid", "error", "cost_class", "cached", "approximate"}`. For a request that Menura rejects, `valid` is `false`, `error` is the `accipiter.error` document that the query would answer, and the other three are `null`. Otherwise `error` is `null`, `cached` is whether the query would be answered from the cache now (it tells no more than CCH-1.8 accepts), and `approximate` is `{"rows", "bytes"}`, or `null`. Any other failure, such as a ticket that is not valid, is answered as for a query.
- **JOB-7.2b.** **Cost class.** It comes from the rows that the query would read: the sum of what the engine estimates for each table scan (EXD-7.2). Below 10 million it is `light`; below 1 000 million, `medium`; from there on, `heavy` **[Default]**. If a scan has no estimate, it is `unknown`. `approximate.rows` is the estimate of the last operator, never above the maximum of rows of the lane, and `approximate.bytes` that number by the width of the columns, 16 bytes for a text. The plan is asked for in a worker process of the lane of the caller, with its turn.
- **JOB-7.3.** Every estimated figure is delivered marked as approximate. If the engine offers no reliable estimate, the class is `unknown`; Accipiter MUST NOT invent one. **Reliable** is measured, not supposed: over the DuckLake data of the load test, the estimated rows read are between half and twice the real ones in at least 95 of 100 different queries. If a kind of table does not reach it, its class is always `unknown`, and the guide says so.
- **JOB-7.4.** It MUST NOT reveal the SQL, the plan of the engine or data.
- **JOB-7.5.** It counts toward requests per minute, and consumes no daily quota.

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | Checking an invalid request | Menura diagnostics; nothing executed | JOB-7.2 |
| 2 | Checking, with no estimate available | Class `unknown` | JOB-7.3 |
| 3 | The response of a check | No SQL and no plan of the engine | JOB-7.4 |
| 4 | A check of a query that reads a summary, and of one that reads its base table | The class of each, from the rows it reads | JOB-7.2b |
| 5 | A check of a query already in the cache, and of the same one by a user with other permissions | `cached` `true`; `false` | JOB-7.2a |
