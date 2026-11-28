# API door: batch

## Purpose

How a client sends the several queries of a dashboard in one call and collects each result on
its own.

## Depends on

[`query.md`](query.md) (API-3), [`transport.md`](transport.md).

## API-5 Batch

- **API-5.1.** `POST /v1/batch` receives up to 50 requests **[Default]** and a mandatory session ticket. It answers at once with one `request_id` per request.
- **API-5.2.** Each request of the batch goes through the ten stages separately, with its audit record, its turn and its receipt. The failure of one does not affect the others.
- **API-5.3.** Each result is collected with `GET /v1/requests/{id}/result`, which waits until it is ready (at most, the time of the lane) and delivers it as in API-3. With HTTP/2, the client requests them all at once over a single connection.
- **API-5.4.** A batch result that is not collected is discarded after 5 minutes **[Default]**. Meanwhile it is stored encrypted and only whoever requested it collects it.

## Fields, configuration and codes

| Code | Rule | Class |
|---|---|---|
| `ACC_API_BATCH_TOO_LARGE` | API-5.1 | `invalid_request` |
| `ACC_API_BATCH_SESSION_REQUIRED` | API-5.1 | `invalid_request` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | A batch of 8 requests, one with an error | Seven results and one error; eight audit records | API-5.2 |
| 2 | A batch without a session | `ACC_API_BATCH_SESSION_REQUIRED` | API-5.1 |
| 3 | A batch result collected by another user | 404 | API-5.4 |
