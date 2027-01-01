# API door: batch

## Purpose

How a client sends the several queries of a dashboard in one call and collects each result on
its own.

## Depends on

[`query.md`](query.md) (API-3), [`../../behavior/jobs/background.md`](../../behavior/jobs/background.md) (JOB-1, JOB-3), [`transport.md`](transport.md).

## API-5 Batch

- **API-5.1.** `POST /v1/batch` receives up to 50 requests **[Default]** and a mandatory session ticket. It answers at once with one `request_id` per request. The body is `{"requests": [<accipiter.request>, …]}`; the ticket goes in the header or in the member `session` of the body (API-2.3a), and a `session` inside a request is `ACC_REC_REQUEST_MALFORMED`, as is an `idempotency_key` or an `allow_background` of `true`. The answer is 202 with `{"request_ids": [...]}`, in the order of the requests. A body that is not well formed, or with no request, rejects the whole batch; an error of one request after that is of that request alone.
- **API-5.1a.** **Limits.** Each request of a batch counts in the requests per minute; if they do not all fit, the batch is rejected whole with `ACC_LIM_RATE`. Its requests wait, without holding a process, until their user has a free simultaneous request (LIM-4.3), and then take their turn in the lane. Batches need `[jobs]`, which holds the key of what is stored (JOB-1.6).
- **API-5.2.** Each request of the batch goes through the ten stages separately, with its audit record, its turn and its receipt. The failure of one does not affect the others.
- **API-5.3.** Each result is collected with `GET /v1/requests/{id}/result`, which waits until it is ready (at most, the time of the lane) and delivers it as in API-3. With HTTP/2, the client requests them all at once over a single connection. Any replica answers. Past that time it answers `ACC_JOB_NOT_READY`, and it can be asked again. Collecting follows JOB-3.1 to JOB-3.3a and JOB-3.6, as the result of a job; a request that is not of a batch answers `ACC_REC_REQUEST_NOT_FOUND`. The status and the cancellation of each request are those of API-6.
- **API-5.4.** A batch result that is not collected is discarded after 5 minutes **[Default]**. Meanwhile it is stored encrypted and only whoever requested it collects it. The time counts from its end, whether it was collected or not. What it takes counts in the quotas of JOB-1.4.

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
| 4 | A batch of 30 requests of a user with 8 simultaneous ones | All end; never more than 8 at once | API-5.1a |
| 5 | A batch that does not fit in the requests per minute | `ACC_LIM_RATE`; nothing runs | API-5.1a |
| 6 | A result collected through another replica | The same result | API-5.3 |
