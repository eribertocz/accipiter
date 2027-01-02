# Errors

## Purpose

How every failure is reported: one registry of codes, one error document, and one translation
of each error class to the protocol of each door.

## Depends on

[`../contracts/error.md`](../contracts/error.md), [`identity/responses.md`](identity/responses.md) (IDN-11), [`../roadmap.md`](../roadmap.md) (RDM-4.1), [`../doors/mcp.md`](../doors/mcp.md), [`../doors/sql.md`](../doors/sql.md).

## ERR-1 Principles

- **ERR-1.1.** Every failure produces an error with a code. There are no errors without a code and no free-text errors.
- **ERR-1.2.** There is a single registry of Accipiter codes, kept in this specification (`reference/error-codes.md`, generated). Each code appears once, with its class, and an automatic check MUST verify that the source code emits no code outside the registry.
- **ERR-1.3.** Menura codes (compilation and `REXE`) are delivered with their original code and `source = "menura"`. Accipiter MUST NOT rename them or group them under a code of its own. A compilation code carries the message of its Menura diagnostic. A `REXE` code that Accipiter's own executor raises (EXD-6.1, EXE-4.2) carries the fixed message and the class of the table below, with `source = "menura"`. So does any other Menura code that the engine raises while the query runs and that the executor recognizes by its prefix (EXD-6.5): one class and one message for all of them.

| Code | Class | Message |
|---|---|---|
| `REXE-01` | `result_limit` | The result has more rows than the maximum. |
| `REXE-02` | `timeout` | The query exceeded its time limit. |
| `REXE-03` | `unavailable` | The time-zone data of the data store does not match the plan. |
| `REXE-04` | `unavailable` | A table does not match its pinned version. |
| Any other Menura code raised while the query runs (EXD-6.5) | `invalid_query` | The query failed while it ran in the data store. |

- **ERR-1.4.** A published code never changes meaning and is never reused.
- **ERR-1.5.** The message of an Accipiter error is a fixed English text per code. It MUST NOT contain: data values, filter values, SQL, physical names of tables or columns, internal addresses, file paths or the original message of the data store.
- **ERR-1.6.** The internal detail of an error is written only to the restricted technical log (OPS-5.3), tied to the `request_id`. Whoever has `accipiter:operate` reads it by that identifier. The detail is composed by Accipiter from fixed texts and identifiers, and never holds a data value, a filter value, a parameter or SQL (PRI-12). The original message of the data store is written nowhere: not to the restricted log, the general stream, traces, metrics or the audit log, because the engine may quote the values it failed on. In its place the executor gives the class of the engine error (EXD-6.6).
- **ERR-1.7.** Requesting something that does not exist and requesting something that belongs to another user MUST give the same response (`not_found`), with the same body. This applies to jobs, receipts, sessions, pages and exported files.
- **ERR-1.8.** The three doors deliver the same code and the same class for the same failure, each in the format of its protocol (ERR-3).
- **ERR-1.9.** An unexpected failure MUST become `ACC_INTERNAL`, with `request_id` and without detail. The main process MUST NOT stop because one request failed.

- **ERR-1.10.** **Messages.** The fixed message of each code (ERR-1.5) is in the table below. A code gets its message in the same specification change that brings its version into work; the `error-registry` check fails when the code emits a code with no message. The exact codes of identity that only the audit log receives (IDN-11.4) need no message, nor do the exact causes of an invalid session ticket (SES-2.6), whose class is `None: it is an event`, nor do the codes that are only events and never reach a client: those whose class in the registry is `None: it is an event` (for example `ACC_IDN_SCOPE_ABOVE_CEILING`, IDN-6.3).

| Code | Message |
|---|---|
| `ACC_ADM_CONFIG_INVALID` | The configuration is invalid. |
| `ACC_ADM_USAGE_INVALID` | The command line is invalid. |
| `ACC_NOT_YET_AVAILABLE` | This function is not available in this version. |
| `ACC_INTERNAL` | An unexpected error occurred. |
| `ACC_API_UNKNOWN_PARAMETER` | The request has an unknown parameter. |
| `ACC_API_UNSUPPORTED_MEDIA_TYPE` | The request body must be application/json in UTF-8. |
| `ACC_API_ORIGIN_NOT_ALLOWED` | The origin of the request is not allowed. |
| `ACC_API_NOT_FOUND` | The path does not exist. |
| `ACC_API_METHOD_NOT_ALLOWED` | The method is not allowed for this path. |
| `ACC_IDN_TOKEN_MISSING` | An access token is required. |
| `ACC_IDN_TRUST_BUNDLE_INVALID` | The file of trusted authorities is not valid. |
| `ACC_IDN_TOKEN_INVALID` | The access token is not valid. |
| `ACC_IDN_SCOPE_INSUFFICIENT` | The access token does not have the required scope. |
| `ACC_IDN_TOO_MANY_FAILURES` | Too many invalid access tokens. Try again later. |
| `ACC_IDN_DEV_REQUEST_INVALID` | The request for a development token is invalid. |
| `ACC_REC_REQUEST_TOO_LARGE` | The request is too large. |
| `ACC_REC_REQUEST_MALFORMED` | The request is malformed. |
| `ACC_REC_QUERY_OR_SQL` | The request must contain exactly one of query and sql. |
| `ACC_REC_RESULT_FORMAT_TOO_LARGE` | The result is too large for the json format; use arrow. |
| `ACC_REC_RESULT_SCHEMA_MISMATCH` | The result does not match the plan. |
| `ACC_REC_NO_ACTIVE_MODEL` | No model is active. |
| `ACC_REC_NO_DATA_PUBLICATION` | No data publication is available. |
| `ACC_REC_NO_EXECUTOR` | No executor is available for the data source. |
| `ACC_REC_CANCELLED` | The request was cancelled. |
| `ACC_API_NOT_ACCEPTABLE` | The requested media type cannot be produced. |
| `ACC_API_IDEMPOTENCY_MISMATCH` | The idempotency key was used with a different request. |
| `ACC_AUD_INTEGRITY_BROKEN` | The audit log failed its integrity check. |
| `ACC_AUD_RANGE_EXPIRED` | That period of the audit log has expired. |
| `ACC_AUD_RANGE_REQUIRED` | Give a valid time range. |
| `ACC_AUD_SEAL_DELAYED` | Sealing of the audit log is delayed. |
| `ACC_AUD_SEARCH_INVALID` | The search of the audit log is not valid. |
| `ACC_AUD_UNAVAILABLE` | The audit log is unavailable. Try again later. |
| `ACC_RCP_SIGNING_UNAVAILABLE` | The receipt signing key is unavailable. Try again later. |
| `ACC_LIM_RATE` | Too many requests. Try again later. |
| `ACC_LIM_CONCURRENCY` | Too many requests at the same time. Try again later. |
| `ACC_LIM_RESULT_BYTES` | The result exceeds the maximum size. |
| `ACC_LIM_QUOTA` | The daily quota is exhausted. Try again after it resets. |
| `ACC_LIM_QUEUE_FULL` | Too many requests are waiting. Try again later. |
| `ACC_LIM_QUEUE_TIMEOUT` | The request waited too long for its turn. Try again later. |
| `ACC_LIM_SLOW_CLIENT` | The client did not read the response in time. |
| `ACC_LIM_OVERLOADED` | The service is busy. Try again later. |
| `ACC_LIM_SOURCE_CIRCUIT_OPEN` | The data is temporarily unavailable. Try again later. |
| `ACC_LIM_MEMORY_BUDGET` | The declared memory exceeds the budget. |
| `ACC_EXD_ENGINE_VERSION` | The version of the data store engine is not supported. |
| `ACC_EXD_ENGINE_ERROR` | The data store failed to run the query. |
| `ACC_EXD_NOT_A_QUERY` | The plan is not a read-only query. |
| `ACC_EXD_PARAMETER_TYPE` | A parameter of the plan has an unsupported type. |
| `ACC_EXD_PIN_KIND_UNSUPPORTED` | This version cannot read a table of the query. |
| `ACC_EXD_RESOURCES_EXCEEDED` | The query exceeded the resources of its lane. |
| `ACC_EXD_SOURCE_UNAVAILABLE` | A data source is unavailable. Try again later. |
| `ACC_EXD_SOURCE_ENGINE_MISMATCH` | A data source is not of the declared type. Try again later. |
| `ACC_EXD_VERSION_EXPIRED` | The data version of this publication is no longer available. |
| `ACC_EXD_WORKER_LOST` | The query worker stopped unexpectedly. |
| `ACC_OPS_SECRET_INVALID` | A secret does not have the form its use requires. |
| `ACC_OPS_SECRETS_PERMISSIONS` | The secrets store has unsafe permissions. |
| `ACC_OPS_SEALS_NOT_SEPARATE` | The seals place must be separate from the durable store. |
| `ACC_OPS_STORAGE_FULL` | Storage is full. Try again later. |
| `ACC_OPS_STORAGE_UNAVAILABLE` | Storage is unavailable. Try again later. |
| `ACC_ADM_MODEL_INVALID` | The model is invalid. |
| `ACC_ADM_MODEL_INCOMPATIBLE` | The model is not compatible with the active data publication. |
| `ACC_ADM_SECOND_APPROVER_REQUIRED` | A second approver is required. |
| `ACC_ADM_MODEL_REQUEST_INVALID` | The model registration request is invalid. |
| `ACC_ADM_MODEL_NOT_PROPOSED` | The model version has not been proposed. |
| `ACC_ADM_MODEL_NOT_FOUND` | The model version does not exist. |
| `ACC_ADM_MODEL_ACTIVATION_CONFLICT` | Another change of the active model happened at the same time. Try again. |
| `ACC_RCP_NOT_FOUND` | The receipt does not exist. |
| `ACC_RCP_MALFORMED` | The receipt or the request about receipts is malformed. |
| `ACC_RCP_REGENERATION_MISMATCH` | The receipt detail could not be regenerated faithfully. |
| `ACC_RCP_REGENERATION_UNAVAILABLE` | The receipt detail cannot be regenerated now. Try again later. |
| `ACC_REC_REQUEST_NOT_FOUND` | The request does not exist. |
| `ACC_OPS_CONDITIONAL_WRITE_UNSUPPORTED` | The durable store does not support conditional writes. |
| `ACC_OPS_LOCAL_PLACE_SHARED` | A local storage directory is already used by another replica. |
| `ACC_OPS_KEY_REUSED` | Two uses of keys share the same key. |
| `ACC_REC_SESSION_CONFLICT` | The reference time or time zone of the request differs from that of its session. |
| `ACC_SES_TICKET_INVALID` | The session ticket is not valid. |
| `ACC_SES_EXPIRED` | The session has expired. Renew it or open a new one. |
| `ACC_SES_TIME_ZONE_UNKNOWN` | The time zone is unknown. |
| `ACC_SES_TIME_ZONE_NOT_ALLOWED` | This deployment does not allow choosing the time zone. |
| `ACC_SES_PUBLICATION_NOT_AVAILABLE` | The data publication is not available for a session. |
| `ACC_SES_PUBLICATION_WITHDRAWN` | The data publication was withdrawn. Renew the session or open a new one. |
| `ACC_SES_MODEL_INCOMPATIBLE` | The active model is not compatible with the requested data publication. |
| `ACC_SES_PINNED_STATE_GONE` | What the session pinned is no longer available. Open a new session. |
| `ACC_SES_UNAVAILABLE` | The state of sessions cannot be checked right now. Try again later. |
| `ACC_CCH_PURGE_INVALID` | The cache purge request is invalid. |
| `ACC_CCH_PURGE_UNAVAILABLE` | The cache cannot be purged right now. Try again later. |
| `ACC_DIS_NOT_FOUND` | The element does not exist. |
| `ACC_DIS_CURSOR_INVALID` | The cursor is not valid. Start again from the first page. |
| `ACC_DIS_REQUEST_INVALID` | The discover request is invalid. |
| `ACC_DIS_SEARCH_TOO_LONG` | The search text is too long. |
| `ACC_DIS_VALUE_SEARCH_FIELD_INVALID` | A field listed for the search by value cannot be searched. |
| `ACC_DIS_VALUE_SEARCH_FIELD_EXCLUDED` | A field listed for the search by value is excluded from it. |
| `ACC_DIS_VALUE_SEARCH_FIELD_TOO_LARGE` | A field listed for the search by value has too many values. |
| `ACC_MCP_ORIGIN_NOT_ALLOWED` | The origin of the request is not allowed. |
| `ACC_ADM_WARM_PLAN_INVALID` | The warm plan is invalid. |
| `ACC_API_BATCH_SESSION_REQUIRED` | A batch needs a session ticket. |
| `ACC_API_BATCH_TOO_LARGE` | The batch has too many requests. |
| `ACC_JOB_EXPIRED` | The result has expired. |
| `ACC_JOB_EXPORT_FORMAT` | The export format is not offered, or cannot hold a column of this result. |
| `ACC_JOB_INTERRUPTED` | The job was interrupted. Create it again. |
| `ACC_JOB_NOT_ENABLED` | This installation does not offer jobs. |
| `ACC_JOB_NOT_FOUND` | The job does not exist. |
| `ACC_JOB_NOT_READY` | The result is not ready yet. |
| `ACC_JOB_PAGE_OUT_OF_RANGE` | The page does not exist. |
| `ACC_JOB_PERMISSIONS_CHANGED` | Your permissions changed. Create the job again. |
| `ACC_JOB_RESULT_CORRUPT` | The stored result cannot be used. Create the job again. |
| `ACC_JOB_STORAGE_FULL` | There is no room for more stored results. Try again later. |
| `ACC_JOB_USER_QUOTA` | Your stored results reach your quota. Wait until some expire. |
| `ACC_REC_IDEMPOTENCY_CONFLICT` | The idempotency key was used with another request. |

## ERR-2 The error document

- **ERR-2.1.** Every error is represented as an `accipiter.error` document (`contracts/error.md`), with: `code`, `class`, `source`, `message`, `request_id` and, when they apply, `location`, `retry_after_seconds` and `diagnostics`.
- **ERR-2.2.** `location` is a JSON Pointer (RFC 6901) into the request. For Menura diagnostics, the location Menura gives is delivered.
- **ERR-2.3.** `diagnostics` contains every diagnostic of a Menura compilation error, in the order Menura delivers them. `code` and `message` of the document repeat those of the first.
- **ERR-2.4.** `retry_after_seconds` is mandatory in the classes `rate_limited` and `unavailable`. In `rate_limited` it is the whole number of seconds, rounded up, until the limit that refused would admit the request (LIM-1.3, IDN-11.7). In `unavailable` it is 30 **[Default]**, unless the rule of the code states another value. The API door also sends it as `Retry-After`.

## ERR-3 Classes and their translation per door

| Class | Meaning | API (HTTP) | SQL (gRPC) |
|---|---|---|---|
| `invalid_request` | The request is malformed | 400 | `INVALID_ARGUMENT` |
| `unauthenticated` | No token or an invalid token | 401 | `UNAUTHENTICATED` |
| `forbidden` | Insufficient scope | 403 | `PERMISSION_DENIED` |
| `not_found` | Does not exist or belongs to another user | 404 | `NOT_FOUND` |
| `conflict` | Clashes with the current state | 409 | `ABORTED` |
| `gone` | Existed and is no longer available (expired, version outside the window) | 410 | `FAILED_PRECONDITION` |
| `too_large` | The request exceeds the maximum size | 413 | `RESOURCE_EXHAUSTED` |
| `invalid_query` | Menura rejected the question | 422 | `INVALID_ARGUMENT` |
| `result_limit` | The result exceeds a maximum (rows, format) | 422 | `OUT_OF_RANGE` |
| `rate_limited` | Too many requests or a full queue | 429 | `RESOURCE_EXHAUSTED` |
| `cancelled` | Cancelled by the client or an operator | 409 | `CANCELLED` |
| `timeout` | Exceeded the timeout | 504 | `DEADLINE_EXCEEDED` |
| `unavailable` | Something needed to serve is missing: data store, model, publication, audit log | 503 | `UNAVAILABLE` |
| `not_implemented` | The function does not exist yet in this version (RDM-4.1), or this installation does not offer it (JOB-1.6) | 501 | `UNIMPLEMENTED` |
| `internal` | Unexpected failure | 500 | `INTERNAL` |

- **ERR-3.1.** In the API door, the error body uses RFC 9457 (`application/problem+json`): `type` is a stable address per code, `urn:accipiter:error:<code>`, `title` is the fixed message, `status` is the HTTP status that the code's table gives, if it gives one (405, 406, 415), and otherwise that of the class in the table, and the fields of `accipiter.error` go as extension members.
- **ERR-3.2.** In the MCP door, the error is delivered as a tool result marked as an error, with the `accipiter.error` document as structured content (`doors/mcp.md`).
- **ERR-3.3.** In the SQL door, the `accipiter.error` document travels in the detail of the gRPC status (`doors/sql.md`).
- **ERR-3.4.** The `unauthenticated` and `forbidden` responses also follow IDN-11.
- **ERR-3.5.** A code whose table gives an HTTP status instead of a class takes the class of that status in the table above: 401 is `unauthenticated`, 403 `forbidden`, 429 `rate_limited`.

## Fields, configuration and codes

| Code | Rule | Class |
|---|---|---|
| `ACC_INTERNAL` | ERR-1.9 | `internal` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A data store error with table names in its message | The client does not see them; the restricted log holds the class of the error, not the message | ERR-1.5, ERR-1.6 |
| 1a | A query whose engine conversion error quotes a planted value, on a running server | The planted value appears in none of standard error, standard output, exported telemetry or the audit log | ERR-1.6 |
| 2 | A job of another user and a nonexistent job | Identical responses | ERR-1.7 |
| 3 | An unexpected failure injected in a stage | `ACC_INTERNAL`; the process keeps serving | ERR-1.9 |
| 4 | A search for codes in the source code | None outside the registry | ERR-1.2 |
