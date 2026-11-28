# Jobs: pages

## Purpose

How a large result is read page by page, with every page taken from the same computed result.

## Depends on

[`background.md`](background.md) (JOB-3), [`../receipt/result-fingerprint.md`](../receipt/result-fingerprint.md) (RCP-3.7).

## JOB-6 Pages

- **JOB-6.1.** A set of pages is a result computed **once** and stored, which is read by page number. Every page comes from that same result, so the pages always agree with each other.
- **JOB-6.2.** Creating the set is a normal request (`accipiter:query`). If it ends within the time of the interactive lane, the response already carries the first page; otherwise it continues as a job.
- **JOB-6.3.** The order of the rows is that of the stored result. Without an order requested in the query, the order is arbitrary but fixed within the set.
- **JOB-6.4.** The page size is chosen by the client when creating the set, up to 10 000 rows **[Default]**. The response states the total of rows and of pages.
- **JOB-6.5.** Each page carries a receipt with two fingerprints: that of the page and that of the complete result (RCP-3.7).
- **JOB-6.6.** The set expires after 30 minutes without use, and at most 4 hours after it was created **[Default]**.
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
