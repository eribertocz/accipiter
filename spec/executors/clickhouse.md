# ClickHouse executor

## Purpose

How Accipiter runs a compiled plan on ClickHouse, an external server: connection, engine
version, parameters bound on the server, limits, cancellation, data versions and errors.

**Basic difference from DuckDB.** ClickHouse does not run inside Accipiter or in processes of
its own. There are no worker processes: the main process sends the query over the network and
receives the stream. Memory and time caps are applied by ClickHouse per query, with the values
Accipiter sends.

## Depends on

[`duckdb.md`](duckdb.md) (EXD-5.5, EXD-6, EXD-7, EXD-8), [`../behavior/request-path.md`](../behavior/request-path.md) (REC-1.3, REC-8.2, REC-8.5, REC-11.6), [`../behavior/receipt/user-receipt.md`](../behavior/receipt/user-receipt.md) (RCP-2.5), [`../behavior/limits/circuit-breaker.md`](../behavior/limits/circuit-breaker.md) (LIM-9), [`../behavior/session/tickets.md`](../behavior/session/tickets.md) (SES-4.6, SES-8.1), [`../behavior/errors.md`](../behavior/errors.md) (ERR-1.6).

**[Verified: official documentation, 2026-11-28]**

| Fact | Source |
|---|---|
| The official Rust client (`clickhouse`) delivers the result of a query as an Arrow stream (`fetch_arrow`), and allows setting options per query (`with_option`) and a query identifier (`query_id`) | ClickHouse documentation, Rust client; examples of version 0.15 |
| ClickHouse limits per query: time (`max_execution_time`), rows and bytes of the result (`max_result_rows`, `max_result_bytes`), memory (`max_memory_usage`) | ClickHouse documentation, "Query complexity" |
| `result_overflow_mode` decides what happens when the result limit is exceeded: fail or **truncate** | Same |
| Limits are checked per block, so they can be slightly exceeded | Same |
| The setting `cancel_http_readonly_queries_on_client_close` cancels a read query when the client closes the connection | ClickHouse documentation, session settings |
| Because the response arrives as a stream, an error may appear after rows were received | ClickHouse documentation, Rust client |

## EXC-1 Connection

- **EXC-1.1.** Accipiter connects to ClickHouse with the official Rust client, over HTTPS. An unencrypted connection is allowed only with an `environment` other than `production`.
- **EXC-1.2.** Accipiter uses a ClickHouse user of its own, which can only read and change settings per query (the read-only mode that allows settings: the SQL of Menura carries its own `SETTINGS` clause, Menura EXE-1.3), with permission only over the databases and tables declared in the manifest. Its credentials are read from the secrets store and do not appear in logs or errors.
- **EXC-1.3.** At start-up and on adopting each publication, Accipiter MUST check that its user **cannot write**. If it can, the source is declared unusable and an alarm is recorded. **[To verify]**
- **EXC-1.4.** Accipiter sends no setting that relaxes that restriction.
- **EXC-1.5.** Accipiter uses no ClickHouse sessions and no temporary tables, and creates no object on the server.

## EXC-2 Engine version

- **EXC-2.1.** At start-up, on adopting each publication and after each reconnection, Accipiter reads the version of the server and compares it with the exact version pinned by the Menura version in use.
- **EXC-2.2.** If they differ and `allow_untested_version = false` (the default), the source is declared unusable and the requests that need it fail with `ACC_EXC_ENGINE_VERSION`.
- **EXC-2.3.** If they differ and `allow_untested_version = true`, queries are executed, and **every** receipt carries the warning `engine_untested_version` and the status `verifiable_with_warnings` (RCP-2.5). Start-up records an alarm with the two versions.
- **EXC-2.4.** If the time-zone data of the server does not match that of the plan, the request fails without executing (`REXE-03`). This rule has no exception: `allow_untested_version` does not affect it. The executor reads the version of the time-zone data of the server before executing, as the executor contract states (Menura EXE-6.1).
- **EXC-2.5.** Results computed with an untested version are not stored in the cache **[Default]**.

## EXC-3 Execution

- **EXC-3.1.** The SQL is sent as it is in the plan (REC-1.3).
- **EXC-3.2.** **Parameters.** Values MUST travel apart from the SQL text, as parameters ClickHouse binds **on the server**. Accipiter MUST NOT use any client mechanism that inserts the values into the text before sending it, even if it escapes them. In the SQL of Menura the parameter `n` is written `{pn:<type>}`, and the executor sends it as the query parameter `pn` (over HTTP, `param_pn`), in the ClickHouse text format for that type, with null as `\N` (Menura E6-7.3 and EXE-2.3). The official client allows it with `Query::param(name, value)`, which sends `param_<name>` to the server. **The method `bind()` of the client MUST NOT be used**: it inserts the values into the text on the client side. An automatic check MUST fail if the code of the executor uses `bind()`. **[Verified: official `clickhouse` client, server-side parameters, 2026-11-28]**
- **EXC-3.3.** Each parameter is converted according to the normative table of the executor contract for ClickHouse. A decimal does not pass through floating point.
- **EXC-3.4.** The result is received as an Arrow stream and delivered in batches, without accumulating it. Types and schema are checked as in EXD-5.5 and REC-8.5.
- **EXC-3.5.** The settings that affect results are set by the SQL of Menura itself, in its `SETTINGS` clause (Menura E6-7.8). The executor MUST NOT set or change any of them. It sends only those of limits (EXC-4.1). **[Verified: Menura specification author, 2026-11-28]**
- **EXC-3.6.** Each query carries a unique identifier derived from the `request_id`, so that it can be cancelled and found in the logs of ClickHouse.

## EXC-4 Limits and cancellation

- **EXC-4.1.** Accipiter sends with each query: timeout, maximum rows and bytes of the result, and maximum memory, taken from the effective limits (REC-8.2) and from the lane.
- **EXC-4.2.** The overflow mode of the result MUST be **fail**. Accipiter MUST never use the mode that truncates the result.
- **EXC-4.3.** Because ClickHouse checks its limits per block, Accipiter also counts rows, bytes and time on its own, as in EXD-6.1 and EXD-6.2. Whichever is met first holds.
- **EXC-4.4.** **Cancellation.** Cancelling closes the connection of the query (with the setting that cancels on close) and, in addition, sends the order to kill that query by its identifier. If after 5 seconds **[Default]** the query is still alive, an alarm is recorded.
- **EXC-4.5.** The maximum of simultaneous queries against the server is the one declared for the source (LIM-9.1). There are no worker processes per lane: each lane declares how many of those queries it may occupy, and the sum does not exceed the maximum of the source.
- **EXC-4.6.** **Error in the middle of the stream.** The executor MUST detect an error that arrives after rows were received, and treat the result as failed (REC-11.6). A stream that ends without its end marker is a failure.

## EXC-5 Data versions

- **EXC-5.1.** Today every ClickHouse table is a live table: it has no version. Its results are not stored in the cache, its receipt says `not_reproducible`, it cannot be repeated and it allows no sessions in the past.
- **EXC-5.2.** Within a session, two queries over a ClickHouse table may give different results (SES-8.1).
- **EXC-5.3.** **Versioned tables (phase 1.5 of Mergus, MG-REQ-0244).** Mergus will write in each publication a new, immutable physical table, `<physical>__<data_token>`, and the pin will be `clickhouse_table {table}`. Reading that physical table pins the read: there is no need to check before and after. From then on those tables stop being live tables: they are stored in the cache, can be repeated and allow sessions in the past, while the physical table exists (`readable_until`).
- **EXC-5.4.** To meet `REXE-04`, the executor checks that the SQL of the plan reads exactly the physical table of the pin. Accipiter cannot change the name in the SQL (REC-1.3). **[To verify]**
- **EXC-5.5.** If the physical table no longer exists, the request fails with `ACC_EXD_VERSION_EXPIRED`.

## EXC-6 Errors

- **EXC-6.1.** An error message of the server that starts with the prefix `<CODE>:` of the executor contract is delivered with that Menura code.
- **EXC-6.2.** ClickHouse errors for time, rows or memory are translated to `REXE-02`, `REXE-01` and `ACC_EXC_RESOURCES_EXCEEDED`.
- **EXC-6.3.** Any other error becomes `ACC_EXC_ENGINE_ERROR`. The message and the numeric code of ClickHouse go only to the technical log (ERR-1.6).
- **EXC-6.4.** Server unreachable, credentials rejected or connection timeout: `ACC_EXC_SOURCE_UNAVAILABLE`, which counts toward the circuit breaker (LIM-9.2).

## EXC-7 Progress, estimate and fidelity

- **EXC-7.1.** Progress and estimate follow EXD-7. **[To verify]**
- **EXC-7.2.** The Menura conformance cases for the ClickHouse dialect MUST run through this executor, against the exact pinned version, and every result MUST match (as EXD-8).
- **EXC-7.3.** **Fingerprint across engines.** The fingerprint of the same request in DuckDB and in ClickHouse is NOT guaranteed equal (RCP-3.6). A test compares both over the conformance cases and reports the differences; that report decides whether a future version can promise more.

## Fields, configuration and codes

```toml
[executors.clickhouse.sources.events]    # from 0.13.0 (ADM-2.12); logical name = data_source of the plan
url = "https://clickhouse.company.example:8443"
user = "accipiter_ro"
password = "secret:clickhouse_accipiter_ro"
allow_untested_version = false           # EXC-2
max_concurrent_queries = 16
connect_timeout_seconds = 5
cancel_grace_seconds = 5

[executors.clickhouse.sources.events.lanes]
screen = 8
agents = 3
external = 2
background = 2
warm = 1
```

The maximum memory per query is declared per lane (`behavior/limits/`), in `clickhouse_query_memory`.

| Code | Rule | Class |
|---|---|---|
| `ACC_EXC_ENGINE_VERSION` | EXC-2.2 | `unavailable` |
| `ACC_EXC_NOT_READ_ONLY` | EXC-1.3 | `unavailable`, and alarm |
| `ACC_EXC_SOURCE_UNAVAILABLE` | EXC-6.4 | `unavailable` |
| `ACC_EXC_RESOURCES_EXCEEDED` | EXC-6.2 | `result_limit` |
| `ACC_EXC_ENGINE_ERROR` | EXC-6.3 | `internal` |
| `ACC_EXC_PARAMETER_TYPE` | EXC-3.3 | `internal` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | An unencrypted connection in production | Accipiter does not start | EXC-1.1 |
| 2 | A ClickHouse user with write permission | Source unusable; alarm | EXC-1.3 |
| 3 | After a thousand queries | No new object on the server | EXC-1.5 |
| 4 | The server on another version, default option | `ACC_EXC_ENGINE_VERSION` | EXC-2.2 |
| 5 | The server on another version, with explicit permission | Executed; receipt with `engine_untested_version`; nothing in the cache | EXC-2.3, EXC-2.5 |
| 6 | Other time-zone data, with explicit permission | `REXE-03`, without executing | EXC-2.4 |
| 7 | A capture of what is sent to the server | The SQL is identical to that of the plan; the values travel apart | EXC-3.1, EXC-3.2 |
| 8 | A value with quotes and a semicolon | Treated as data | EXC-3.2 |
| 9 | A decimal of 30 digits | Arrives exact | EXC-3.3 |
| 10 | A result of ten million rows | Memory of the main process stable | EXC-3.4 |
| 11 | One row over the maximum | `REXE-01`; never a truncated result | EXC-4.2, EXC-4.3 |
| 12 | Inspection of the settings sent | The overflow mode is "fail" | EXC-4.2 |
| 13 | A query that exceeds the timeout | `REXE-02`; the query ceases to exist on the server | EXC-4.3, EXC-4.4 |
| 14 | Cancellation | The query disappears from the server in under 5 s | EXC-4.4 |
| 15 | More requests than the maximum of the source | They wait in the queue of their lane | EXC-4.5 |
| 16 | A server error after rows were sent | Failed result; no receipt; nothing in the cache | EXC-4.6 |
| 17 | A query over a ClickHouse table | `not_reproducible`; not stored | EXC-5.1 |
| 18 | A session in the past over a ClickHouse table | The current state is read, with a warning | EXC-5.1, SES-4.6 |
| 19 | A server error with table names | `ACC_EXC_ENGINE_ERROR`, without the message | EXC-6.3 |
| 20 | The server is down | `ACC_EXC_SOURCE_UNAVAILABLE`; the fifth failure opens the circuit breaker | EXC-6.4 |
| 21 | The Menura conformance suite for ClickHouse | Every result matches | EXC-7.2 |
| 22 | The same request in DuckDB and in ClickHouse | Whether the fingerprint matches is reported; it is not a failure | EXC-7.3 |
| 23 | Credentials in logs and errors | Do not appear | EXC-1.2 |

## Open verification

- EXC-1.3: the exact way to check that the user cannot write, without attempting a write.
- EXC-5.4: with Mergus and Menura, that the catalog state of the publication hands Menura the name of the physical table, so that the SQL already names it.
- EXC-7.1: which progress and which estimate ClickHouse offers through its HTTP interface.
