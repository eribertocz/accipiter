# API door: query, receipt, status and cancellation

## Purpose

How a query is requested and delivered over HTTP, how its receipt is obtained, and how a request
is followed and cancelled.

## Depends on

[`transport.md`](transport.md), [`../../behavior/request-path.md`](../../behavior/request-path.md) (REC-11, REC-12.1), [`../../contracts/request.md`](../../contracts/request.md), [`../../contracts/result.md`](../../contracts/result.md), [`../../behavior/audit/reading-and-expiry.md`](../../behavior/audit/reading-and-expiry.md) (AUD-8.2).

## API-3 Query

- **API-3.1.** `POST /v1/query` receives an `accipiter.request` document and returns the result.
- **API-3.2.** `Idempotency-Key`, if it comes as a header, is equivalent to the field `idempotency_key`. If both come and differ, the request is rejected.
- **API-3.3.** **Format.** With `result_format = "arrow"`, the body is an Arrow IPC stream (`application/vnd.apache.arrow.stream`). With `"json"`, an `accipiter.result` document (`application/json`).
- **API-3.4.** **Compression.** Accipiter compresses the body according to `Accept-Encoding`, with `zstd` preferred **[Default]**.
- **API-3.5.** **Buffered delivery.** Accipiter holds the first 8 MiB **[Default]** of the result before sending the first byte. If the result ends or fails within that margin, the client receives a complete response or a clean error, with its HTTP status. Most dashboard queries fit in that margin.
- **API-3.6.** **Streamed delivery.** Past that margin, data is sent as it arrives, with status 200.
- **API-3.7.** **Failure in the middle of the delivery (REC-11.5).** If the request fails after data was sent, Accipiter cuts the response **without** writing the Arrow end-of-stream marker and aborts the HTTP connection (stream reset in HTTP/2; close without the final chunk in HTTP/1.1). An Arrow reader detects it as an incomplete stream. The reason is read at `GET /v1/requests/{id}`.
- **API-3.8.** An Arrow stream without its end-of-stream marker MUST be treated as invalid. The documentation of the API MUST say so prominently.
- **API-3.9.** The `json` format is always built complete before it is sent: it is never left halfway.

## API-4 Receipt

- **API-4.1.** In the `json` format, the receipt goes inside the `accipiter.result` document, in the field `receipt`.
- **API-4.2.** In the `arrow` format, the receipt is obtained with `GET /v1/receipts/{request_id}`, available as soon as the stream ends successfully. This way works in every client and is the guaranteed one.
- **API-4.3.** Reserved. The Arrow format allows metadata per batch, but not every reader exposes it: Python does; the standard Rust reader does not keep it. It is not used in the MVP, and the way of API-4.2 is the only one.
- **API-4.4.** A result whose receipt does not exist (the call of API-4.2 answers 404) MUST be considered invalid (REC-11.4).

## API-6 Status and cancellation

- **API-6.1.** `GET /v1/requests/{id}` returns the status of one's own request: `queued`, `running`, `succeeded`, `failed` or `cancelled`; its approximate position in the queue; its progress; and, if it failed, its `accipiter.error` document.
- **API-6.2.** `DELETE /v1/requests/{id}` cancels one's own request (or any, with `accipiter:operate`).
- **API-6.3.** Closing the connection of a query in progress also cancels it (REC-12.1).
- **API-6.4.** The status of a request is kept for 15 minutes after it ends **[Default]**; afterwards it answers 404. The durable history is "my queries" (AUD-8.2).

## Fields, configuration and codes

| Code | Rule | Class |
|---|---|---|
| `ACC_API_NOT_ACCEPTABLE` | API-3.3 | `invalid_request` (406) |
| `ACC_API_IDEMPOTENCY_MISMATCH` | API-3.2 | `invalid_request` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A small query that fails in the data store | A clean error with its HTTP status; no data | API-3.5 |
| 2 | A query of 1 MiB | A complete response at once | API-3.5 |
| 3 | A query of 1 GiB | Streamed delivery; memory of the main process stable | API-3.6 |
| 4 | A failure after 100 MiB were sent | Stream without end marker; connection aborted; the Arrow reader gives an error | API-3.7 |
| 5 | The receipt of an aborted stream | 404 | API-4.4 |
| 6 | The receipt after a correct stream | Available at once | API-4.2 |
| 7 | The `json` format | The receipt goes in the document | API-4.1 |
| 8 | The connection is closed during a query | The query is cancelled in the data store | API-6.3 |

## Open verification

- API-3.4: `zstd` over HTTP measured against the internal compression of Arrow.
