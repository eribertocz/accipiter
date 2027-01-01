# Request path

## Purpose

The single path every data request follows, in ten stages: what each stage receives, what it
must do and what it must never do. The detail of the stages that belong to other files (session,
cache, receipt, audit log, limits) is in those files; here their order and obligation are fixed.

## Depends on

[`errors.md`](errors.md), [`identity/token-validation.md`](identity/token-validation.md), [`limits/basic.md`](limits/basic.md), [`session/tickets.md`](session/tickets.md), [`cache.md`](cache.md), [`../executors/duckdb.md`](../executors/duckdb.md), [`receipt/user-receipt.md`](receipt/user-receipt.md), [`audit/records.md`](audit/records.md), [`../contracts/request.md`](../contracts/request.md).

Standards and contracts this file relies on:

| Source | For |
|---|---|
| Menura, contract `menura.query` (QRY) | Form of the question; Accipiter defines no language of its own |
| Menura, compiled plan contract (PLN) | SQL, parameters, result schema, cache key, limits |
| Menura, executor contract (EXE, version 1.2.0) | Execution rules and REXE errors |
| RFC 9457 | Error format of the API door (problem details) |
| RFC 9562 | Request identifier (UUID version 7) |
| W3C Trace Context | Trace correlation (`traceparent`) |

## REC-1 Principles

- **REC-1.1.** There is a single path. Every data request, through any door and in any mode (immediate, streamed, batch, background, export, pages, warm, repeat), MUST pass through the same stages in the same order.
- **REC-1.2.** Doors only translate their input into the internal request and the internal result into the format of their protocol. A door MUST NOT validate tokens, compile, read the cache, execute or write to the audit log.
- **REC-1.3.** Accipiter MUST NOT modify the SQL or the parameters Menura delivers: no rewriting, no wrapping, no added clauses, no reordered parameters.
- **REC-1.4.** Accipiter MUST NOT deliver a partial, approximate or truncated result. The only outcomes of a request are: the exact and complete result, an error, or the move to background.
- **REC-1.5.** No data leaves Accipiter before a record of it exists in the audit log (REC-11).
- **REC-1.6.** Accipiter MUST NOT call any address indicated by the client.

## REC-2 The request

- **REC-2.1.** The request is an `accipiter.request` document (`contracts/request.md`). The three doors build it from their own input; the core receives only this document.
- **REC-2.2.** The question goes in `query` (the wide-table form of Menura) or in `sql` (the SQL form of Menura), exactly one of the two. Accipiter MUST NOT interpret, complete or correct its content: it hands it to Menura as it arrived.
- **REC-2.3.** An unknown field in the request MUST be rejected. Fields are never ignored silently. Stage 1 checks the request in this order, and the first check that fails answers, with `location` as a JSON Pointer into the request (ERR-2.2):
  1. size (REC-2.5): `ACC_REC_REQUEST_TOO_LARGE`, without `location`;
  2. a JSON object in UTF-8: `ACC_REC_REQUEST_MALFORMED`, `location` `""`;
  3. `contract`, then `contract_version`: `ACC_REC_REQUEST_MALFORMED` on `/contract` or `/contract_version`. The versions accepted are `1.0.0` up to the highest `1.x.y` of `accipiter.request` that the running version publishes (`1.0.0` in 0.3.0); any other value is not supported (CON-1.4);
  4. unknown fields: `ACC_REC_REQUEST_MALFORMED` on the first unknown member in the lexicographic order of member names;
  5. the type and form of each known field, in the order of `contracts/request.md`: `ACC_REC_REQUEST_MALFORMED` on that field;
  6. exactly one of `query` and `sql` (REC-2.2): `ACC_REC_QUERY_OR_SQL`, `location` `""`;
  7. fields of later versions: `session` (0.4.0), `idempotency_key` (0.11.0) and `allow_background = true` (0.11.0), before the version of each, answer `ACC_NOT_YET_AVAILABLE` on that field, with `operation` `query` and `available_in` (API-2.11). `allow_background = false` is the default and is accepted.
- **REC-2.4.** The request MUST NOT be able to set: roles, attributes, subject, actor, dialect, data source, model version, table versions, or limits above those of its lane. Those values come from the identity, the session and the configuration.
- **REC-2.5.** The request has a maximum size of 1 MiB **[Default]**. It is checked before parsing.
- **REC-2.6.** `time_zone`, if missing, takes the business time zone (`business_time_zone`, mandatory in the configuration before 0.6.0; from then its default is `UTC`, ADM-10.12). If present, it MUST be an IANA name; Menura validates it (`EQRY-02`).
- **REC-2.7.** `reference_time`, if missing, takes that of the session; without a session, the instant the request was received according to the injected clock. Accipiter always hands a `reference_time` to Menura.
- **REC-2.8.** `result_format` is `arrow` (the default) or `json`. The `json` format is allowed only if the result does not exceed 10 000 rows **[Default]**; if it does, the request fails with `ACC_REC_RESULT_FORMAT_TOO_LARGE`. It is never truncated.
- **REC-2.9.** The content of the result is the same in both formats: same values, same columns, same fingerprint in the receipt.

## REC-3 Request identifier

- **REC-3.1.** In stage 1, Accipiter assigns each request a `request_id`: a UUID version 7 (RFC 9562), generated with the injected clock and randomness.
- **REC-3.2.** The `request_id` MUST appear in every response, every error, the receipt and every audit record of that request.
- **REC-3.3.** The client cannot choose the `request_id`. If it sends `traceparent` (W3C Trace Context), Accipiter keeps it for its traces, but does not use it as an identifier or to decide anything. From 0.10.0, at every door that has it, the span of the request has the context it names as its remote parent; its flag `sampled` does not decide what is exported, a value that the W3C form does not allow is ignored, and the request goes on as without it.

## REC-4 The ten stages

The stages run in this order. If one fails, the following do not run, except 9 (record) and 10
(respond), which always run.

| # | Stage | Component | Leaves with |
|---|---|---|---|
| 1 | Receive | Door and core | A request valid in form, with `request_id` |
| 2 | Identify | Identity | Identity (`identity/`) |
| 3 | Limit | Limits | A turn granted in a lane |
| 4 | Pin | Session | Model, data publication, `reference_time`, `time_zone` |
| 5 | Compile | Core, with Menura | Compiled plan |
| 6 | Look up the cache | Cache | A stored result, or nothing |
| 7 | Execute | Executor | Columnar result |
| 8 | Build the receipt | Receipt | Signed receipt |
| 9 | Record | Audit log | Record written |
| 10 | Respond | Core and door | Response delivered |

- **REC-4.1.** Stage 2 MUST complete before the body of the request is read beyond what is needed to check its size. A malformed request from a client without a valid token receives the identity error, not the format error.
- **REC-4.2.** The required scope (IDN-6.6) is checked at the end of stage 2, before stage 3.
- **REC-4.3.** Stage 3 is detailed in `limits/`. Here only this is fixed: it happens **before** pinning and compiling, so a client over its limits consumes neither compilation nor the data store.

## REC-5 Stage 4: pin

- **REC-5.1.** With a session ticket, the model, the publication, the `reference_time` and the `time_zone` of the ticket are used (`session/tickets.md`). If the request also carries a `reference_time` or `time_zone` different from those of the ticket, it is rejected with `ACC_REC_SESSION_CONFLICT`. Both are compared byte for byte with the ticket's `ref` and `tz` as text, not as instants or as resolved zones: a client copies them from the description of the session (SES-5.1). This check comes right after the ticket checks of SES-2.4 and before the triggers of SES-7.4, since it depends only on the request and the ticket.
- **REC-5.2.** Without a ticket, the request is pinned on its own: it takes the active model and the current publication at that instant, and keeps them until the end of the request even if they change meanwhile.
- **REC-5.3.** If there is no active model, the request fails with `ACC_REC_NO_ACTIVE_MODEL`. If there is no usable data publication, with `ACC_REC_NO_DATA_PUBLICATION`.
- **REC-5.4.** What was pinned is written to the audit log and to the receipt.

## REC-6 Stage 5: compile

- **REC-6.1.** Accipiter builds the `menura.query` document with: the question of the request unchanged, and the pinned `time_zone` and `reference_time`.
- **REC-6.2.** Accipiter builds the security context according to IDN-7 and calls `compile` on the pinned model, with the catalog state of the pinned publication and with the option `actor` (IDN-8.2).
- **REC-6.3.** Menura is used only through its public functions. Accipiter MUST NOT depend on any internal detail of Menura.
- **REC-6.4.** If Menura returns a compilation error, Accipiter MUST deliver each diagnostic to the client with its code, its message and its location, **unchanged and with nothing added**. In particular, it MUST NOT distinguish "does not exist" from "not authorized": both arrive as `E_NAME_NOT_FOUND` and are delivered so. The only exception is REC-6.4a.
- **REC-6.4a.** The message of `E0H-01` (an element that the model marks unusable) can name elements that are not in the question. Accipiter MUST deliver that diagnostic with its code and its location, and with this fixed message: `The model marks a requested element unusable; Menura states the cause in its load warnings when it loads the model`. Neither the original message nor any name in it reaches the client, the audit log, a trace or a metric (decision 0137).
- **REC-6.5.** Accipiter MUST NOT deliver any field of the compiled plan to the client: not `sql`, `parameters`, `lineage`, `explanation`, `cache_key` or `data_source`. Those fields appear only in the receipt levels and the technical detail that allow them (`receipt/levels-and-functions.md`, `admin/operations.md`), and in explain, for its scopes (DIS-8.1).
- **REC-6.6.** The warnings of the plan (`warnings`) are written to the audit log, by code only. They MUST NOT be delivered to the client: they are part of the plan and may name datasets the user is not authorized to see. **[Verified: Menura specification author, SCY-4a.1 and PLN-1, 2026-11-28]**
- **REC-6.7.** The function "check and estimate" ends after this stage, executing nothing. Its answer is JOB-7.2a. Since 0.11.0 the estimate takes a turn and a worker process, and executes no query.

## REC-7 Stage 6: look up the cache

- **REC-7.1.** The key is `cache_key.key` of the plan, with no transformation at all.
- **REC-7.2.** If `cache_key.data_versions` is null, the result is neither looked up nor stored in the cache.
- **REC-7.3.** A result taken from the cache follows stages 8, 9 and 10 like any other: it carries its own receipt and its own audit record, which state that it came from the cache.
- **REC-7.4.** A failure of the cache (no answer, damaged entry, invalid seal) MUST NOT fail the request: it is treated as a miss and the request continues to stage 7. The damaged entry is removed and the event is recorded.

## REC-8 Stage 7: execute

- **REC-8.1.** The executor is chosen by `dialect` and `data_source` of the plan. If no executor is configured for that pair, the request fails with `ACC_REC_NO_EXECUTOR`.
- **REC-8.2.** The effective timeout is the lower of `limits.timeout_ms` of the plan and that of the lane. The effective maximum of rows is the lower of `limits.max_rows` of the plan and that of the lane. A null value in the plan imposes no limit of its own.
- **REC-8.3.** When the maximum of rows is exceeded, the execution is cancelled and the request fails with the Menura code `REXE-01`. When the timeout is exceeded, with `REXE-02`, unless REC-8.4 applies.
- **REC-8.4.** **Move to background.** If the request carries `allow_background = true`, the identity has `accipiter:background` and the query reaches the waiting time of the interactive lane without finishing, the request becomes a job and the client receives its identifier. The job starts again in the background lane, with the limits of that lane (JOB-4.3). The answer and the records are those of JOB-4.3a.
- **REC-8.5.** The columns of the result MUST match `result_schema` of the plan in number, order, name and type. If they do not, the request fails with `ACC_REC_RESULT_SCHEMA_MISMATCH`, nothing is delivered or stored, and an alarm is recorded.
- **REC-8.6.** A result is stored in the cache only when it was obtained complete, passed REC-8.5 and meets the version guarantee of the executor contract (`REXE-04`).
- **REC-8.7.** The remaining obligations of the executor are in `executors/`.

## REC-9 One execution for identical requests

- **REC-9.1.** If a replica receives a request whose `cache_key.key` equals that of an execution in progress **on that same replica**, and `data_versions` is not null, the request MUST wait for that result instead of starting another execution. From 0.9.0, an execution is in progress from the moment a worker process takes it (LIM-3.4a). Replicas do not coordinate with each other (OPS-3.2).
- **REC-9.1a.** **With which execution it is shared.** Only with one that has the same effective timeout, maximum of rows and maximum of bytes (REC-8.2, LIM-6.2): otherwise the limit of one lane would decide the answer of another. Nor with one that began before a purge mark the request knows and that covers it, nor with one that reads a version introduced by a withdrawn publication (CCH-6.1, CCH-7.4): who asks after a purge gets a new computation. The request that waits holds its turn and no worker process, and its own timeout runs while it waits.
- **REC-9.1b.** **What is shared is the complete result.** The first request receives it while it is computed; those that wait receive it when it ends, under the maximum per entry of the cache (CCH-2.3), or 64 MiB without a cache. With a cache its memory counts in `memory.max_bytes`; without one, all the results held to be shared take at most 256 MiB per replica **[Default]**, and `docs/installation.md` says that a query nobody shares takes it too. When a result exceeds it, or the memory has no room for it, those that wait stop sharing: each goes on by itself with its normal turn, in the order in which they came, and its timeout starts again then, because it had not begun to execute.
- **REC-9.2.** Every request that shares an execution passes through its own stages 1 to 5 and 8 to 10: its own identity, its own turn, its own receipt and its own audit record.
- **REC-9.3.** Cancelling a request that shares an execution withdraws only that request. The execution is cancelled when no request is left waiting for it.
- **REC-9.4.** If the shared execution fails, every request that waited for it receives the same error, each with its own `request_id`. One exception: when the publication that the execution read has expired (EXD-4.7) and it is not the one of a request that waited, that request stops sharing and goes on by itself, as in REC-9.1b.
- **REC-9.5.** Requests with null `data_versions` do not share an execution **[Default]**.

## REC-10 Retrying without duplicating

- **REC-10.1.** The request MAY carry `idempotency_key`: 1 to 128 printable ASCII characters.
- **REC-10.2.** The key belongs to the identity: its scope is (`issuer_id`, `subject`, `idempotency_key`). Two users with the same key do not affect each other.
- **REC-10.3.** A second request with the same key and the same content MUST join the first if it is still in progress, or return the same job if it moved to background. No other execution is started.
- **REC-10.3a.** **How it joins.** On the replica that runs the first, the second shares its execution as REC-9 does, also when `data_versions` is null. On another replica it waits until the first ends, at most the timeout of its lane, and then goes on as a new request, which the cache normally answers; a job is returned by any replica at once. A query that ended leaves no result behind its key: its retry runs again, as a new request with its own receipt. A first request that failed or was cancelled frees its key.
- **REC-10.3b.** **How a key is kept.** In the work place, as an object whose name is the HMAC-SHA-256 of the identity and the key under the owner digest key (OPS-2.14a), written only if absent. It holds the `request_id`, the same HMAC of the canonical form, and the state; neither the key nor the request can be read from it. If the work place does not answer, a request with a key fails with `ACC_OPS_STORAGE_UNAVAILABLE`, because going on could execute it twice; one without a key goes on.
- **REC-10.4.** A second request with the same key and different content MUST be rejected with `ACC_REC_IDEMPOTENCY_CONFLICT`.
- **REC-10.5.** "Same content" means equality of the canonical form of the request (`contracts/request.md`), not counting `idempotency_key`.
- **REC-10.6.** Keys are kept for 24 hours **[Default]**. After that, the same key is treated as new.

## REC-11 Stages 8, 9 and 10: receipt, record and response

- **REC-11.1.** Every request produces at least one audit record: accepted ones, those rejected at any stage (stage 2 included) and cancelled ones. The exceptions are one refused by overload, which comes before every stage (LIM-10.1), and those of the protocol of the MCP door that MCP-2.2b names.
- **REC-11.2.** **Start record.** Before the first data leaves toward the client, a record with the identity, the request and what was pinned MUST be written. If it cannot be written, the request fails with `ACC_AUD_UNAVAILABLE` and no data is delivered. A request without a ticket retried under SES-7.5 has two attempts, each with its own start record and end record and the same `request_id`; the first ends with `ACC_EXD_VERSION_EXPIRED`, and the response and the receipt are those of the second.
- **REC-11.3.** **End record.** On finishing, the outcome of the request is written: success with the fingerprint and the identifier of the receipt, or the exact error code.
- **REC-11.4.** The receipt is delivered at the end of the response, because the fingerprint is computed while the data passes. A result received without a receipt MUST be considered invalid, and the documentation of each door MUST say so.
- **REC-11.5.** If the end record or the signature of the receipt fails after data was sent, the response MUST end with an explicit error mark of the protocol and without a receipt. The detail per door is in `doors/`.
- **REC-11.6.** If the execution fails in the middle of a streamed delivery, the same as REC-11.5 applies. An interrupted result is never stored in the cache.
- **REC-11.7.** Without an order requested in the query, Accipiter guarantees no row order. The fingerprint of the receipt does not depend on the order.

## REC-12 Cancellation

- **REC-12.1.** If the client drops the connection of an immediate request, Accipiter MUST cancel its execution in the data store, unless other requests share it (REC-9.3).
- **REC-12.2.** A cancelled request is recorded with `ACC_REC_CANCELLED` and with who cancelled it.
- **REC-12.3.** A cancelled result is not stored in the cache.

## Fields, configuration and codes

| Code | Rule | Class |
|---|---|---|
| `ACC_REC_REQUEST_TOO_LARGE` | REC-2.5 | `too_large` |
| `ACC_REC_REQUEST_MALFORMED` | REC-2.1, REC-2.3 | `invalid_request` |
| `ACC_REC_QUERY_OR_SQL` | REC-2.2 | `invalid_request` |
| `ACC_REC_RESULT_FORMAT_TOO_LARGE` | REC-2.8 | `result_limit` |
| `ACC_REC_SESSION_CONFLICT` | REC-5.1 | `invalid_request` |
| `ACC_REC_NO_ACTIVE_MODEL` | REC-5.3 | `unavailable` |
| `ACC_REC_NO_DATA_PUBLICATION` | REC-5.3 | `unavailable` |
| `ACC_REC_NO_EXECUTOR` | REC-8.1 | `unavailable` |
| `ACC_REC_RESULT_SCHEMA_MISMATCH` | REC-8.5 | `internal` |
| `ACC_REC_IDEMPOTENCY_CONFLICT` | REC-10.4 | `conflict` |
| `ACC_REC_CANCELLED` | REC-12.2 | `cancelled` |
| `ACC_AUD_UNAVAILABLE` | REC-11.2 | `unavailable` |
| Menura compilation codes | REC-6.4 | `invalid_query` |
| `REXE-01` (Menura) | REC-8.3 | `result_limit` |
| `REXE-02` (Menura) | REC-8.3 | `timeout` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | The same request through the three doors | Same values, same fingerprint | REC-1.1 |
| 2 | A malformed request with no token | Identity error, not format error | REC-4.1 |
| 3 | A request with an unknown field | `ACC_REC_REQUEST_MALFORMED` | REC-2.3 |
| 4 | A request that tries to set `roles` | Rejected | REC-2.4 |
| 5 | A request with both `query` and `sql` | `ACC_REC_QUERY_OR_SQL` | REC-2.2 |
| 6 | A request larger than 1 MiB | `ACC_REC_REQUEST_TOO_LARGE`, without parsing it | REC-2.5 |
| 7 | No `time_zone` | The business one is used; it shows in the receipt | REC-2.6 |
| 8 | A `reference_time` different from that of the session | `ACC_REC_SESSION_CONFLICT` | REC-5.1 |
| 9 | A client over its limit | Rejected without calling Menura or the data store | REC-4.3 |
| 10 | An unauthorized field and a nonexistent field | Identical responses, `E_NAME_NOT_FOUND` | REC-6.4 |
| 11 | Any response to a user | Contains no `sql`, `lineage` or `explanation` | REC-6.5 |
| 12 | The SQL that reaches the data store | Byte-identical to that of the plan | REC-1.3 |
| 13 | The active model changes in the middle of a request | The request ends with the model it pinned | REC-5.2 |
| 14 | A result one row over the maximum | `REXE-01`, no receipt. In an immediate delivery no row leaves; in a streamed delivery the response ends with an error mark (REC-11.6) | REC-8.3 |
| 15 | An executor that returns a column of another type | `ACC_REC_RESULT_SCHEMA_MISMATCH`; nothing in the cache | REC-8.5 |
| 16 | One hundred identical simultaneous requests on one replica | One execution; one hundred receipts and one hundred audit records | REC-9.1, REC-9.2 |
| 17 | One of two requests that share an execution is cancelled | The other receives its result | REC-9.3 |
| 18 | Identical requests with null `data_versions` | Two executions | REC-9.5 |
| 18a | Two identical simultaneous requests from lanes with different timeouts | Two executions | REC-9.1a |
| 18b | Two identical simultaneous requests whose result is 65 MiB | Both receive it, each with its receipt; two executions | REC-9.1b |
| 19 | A retry with the same key and the same content | One execution | REC-10.3 |
| 20 | Same key, different content | `ACC_REC_IDEMPOTENCY_CONFLICT` | REC-10.4 |
| 21 | The same key in two users | Two independent executions | REC-10.2 |
| 22 | The audit log is down | `ACC_AUD_UNAVAILABLE`; no data leaves | REC-11.2 |
| 23 | A request rejected at stage 2 | Has an audit record | REC-11.1 |
| 24 | The data store fails in the middle of the delivery | Error mark, no receipt, nothing in the cache | REC-11.6 |
| 25 | The cache does not answer | The request is executed and delivered | REC-7.4 |
| 26 | A result taken from the cache | Its own receipt and audit record, marked as cache | REC-7.3 |
| 27 | The client drops the connection | The query is cancelled in the data store | REC-12.1 |
| 28 | `json` with 10 001 rows | `ACC_REC_RESULT_FORMAT_TOO_LARGE` | REC-2.8 |
| 29 | `allow_background` without the scope `accipiter:background` | `REXE-02` when the timeout is exceeded | REC-8.4 |
| 30 | The same query in `arrow` and in `json` | Same fingerprint | REC-2.9 |
| 31 | A ticket whose manifest is gone, sent with a different `reference_time` | `ACC_REC_SESSION_CONFLICT` | REC-5.1 |
| 32 | A ticket with `ref` `2026-11-28T08:00:00-04:00`, sent with `reference_time` `2026-11-28T12:00:00Z` | `ACC_REC_SESSION_CONFLICT` | REC-5.1 |
| 33 | A question over a dataset that the model marks unusable with `E0H-01`, through each door | `E0H-01` with its location and the fixed message; no name of the model that the question does not have | REC-6.4a |
