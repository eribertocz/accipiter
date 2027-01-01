# Jobs: pages

## Purpose

How a large result is read page by page, with every page taken from the same computed result.

## Depends on

[`background.md`](background.md) (JOB-3), [`../receipt/result-fingerprint.md`](../receipt/result-fingerprint.md) (RCP-3.7).

## JOB-6 Pages

- **JOB-6.1.** A set of pages is a result computed **once** and stored, which is read by page number. Every page comes from that same result, so the pages always agree with each other.
- **JOB-6.2.** Creating the set is a normal request (`accipiter:query`). If it ends within the time of the interactive lane, the response already carries the first page; otherwise it continues as a job.
- **JOB-6.2a.** **Request and answer.** `POST /v1/pages` takes `{"request": <accipiter.request>, "page_rows": <integer>}`; `page_rows` is `max_page_rows` when absent, and outside 1 to that value it is `ACC_REC_REQUEST_MALFORMED`. The query runs in the lane of its caller. If it ends there, the answer is 200 with `{"job", "page_rows", "rows", "pages", "first_page"}`, where `first_page` is page 1 as `accipiter.result` when the `result_format` is `json`, and `null` when it is `arrow`. If it reaches the timeout of that lane, it goes on as JOB-4.3, without requiring `accipiter:background`, and the answer is 202 with the same object and `rows`, `pages` and `first_page` in `null`. Its identifier is that of its job, of kind `pages`. The maximum of rows of `json` (REC-2.8) applies to each page, not to the set.
- **JOB-6.3.** The order of the rows is that of the stored result. Without an order requested in the query, the order is arbitrary but fixed within the set.
- **JOB-6.4.** The page size is chosen by the client when creating the set, up to 10 000 rows **[Default]**. The response states the total of rows and of pages. Every page carries them in the headers `Accipiter-Total-Rows` and `Accipiter-Total-Pages`. The pages are numbered from 1, all of them full but the last. A set without rows has one page, empty. Any other number answers `ACC_JOB_PAGE_OUT_OF_RANGE`.
- **JOB-6.5.** Each page carries a receipt with two fingerprints: that of the page and that of the complete result (RCP-3.7).
- **JOB-6.6.** The set expires after 30 minutes without use, and at most 4 hours after it was created **[Default]**. Its use is the last page delivered, known to every replica within a minute; a set of pages is also a job whose result is not collected whole: `GET /v1/jobs/{id}/result` answers `ACC_JOB_NOT_FOUND` for it.
- **JOB-6.7.** Requesting each page passes through JOB-3.

## Fields, configuration and codes

| Code | Rule | Class |
|---|---|---|
| `ACC_JOB_PAGE_OUT_OF_RANGE` | JOB-6.4 | `invalid_request` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | Mergus publishes between page 1 and page 2 | The pages agree; same total | JOB-6.1 |
| 2 | The sum of the rows of every page | Equal to the total; the fingerprint of the total matches | JOB-6.5 |
| 3 | A page out of range | `ACC_JOB_PAGE_OUT_OF_RANGE` | JOB-6.4 |
