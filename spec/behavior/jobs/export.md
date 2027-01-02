# Jobs: export

## Purpose

How a result is exported to a file, and how that file is downloaded.

## Depends on

[`background.md`](background.md) (JOB-3), [`../receipt/levels-and-functions.md`](../receipt/levels-and-functions.md) (RCP-7), [`../audit/records.md`](../audit/records.md) (AUD-2.1a).

## JOB-5 Export

- **JOB-5.1.** It requires `accipiter:query` and `accipiter:export`, and not `accipiter:background`, although it runs in that lane. `POST /v1/exports` takes `{"request": <accipiter.request>, "format": "parquet"}` and answers 202 with the job. The request is checked as a query (REC-2.3), its location counted from `/request`; its `result_format` is `arrow`. Any other member is `ACC_REC_REQUEST_MALFORMED`.
- **JOB-5.2.** Formats: Parquet and Arrow file. CSV and spreadsheets are not offered **[Default: columnar formats, with exact types]**. `format` is `parquet` or `arrow`; any other value, or one that `jobs.exports.formats` does not list, answers `ACC_JOB_EXPORT_FORMAT`.
- **JOB-5.2a.** **The file.** The main process writes it from the batches of the result, in constant memory: a group of rows at most in memory. Parquet is written with the crate `parquet` of the Apache Arrow project (TEC-3), compressed with Snappy **[Default]**, with the Arrow schema in its metadata so that every type comes back exact. The Arrow file is not compressed. The same result gives the same rows and the same fingerprint, and not necessarily the same bytes, because the receipt is another.
- **JOB-5.2b.** **What Parquet cannot hold.** Two types of EXE-3 have no exact form in Parquet (decision 0142):
  - `interval`, alone or inside a list: the crate does not write it, and the type of Parquet loses what is under a millisecond. The job ends as `failed` with `ACC_JOB_EXPORT_FORMAT` once its question is compiled, before the engine runs. The Arrow file holds it.
  - `timestamp` of precision `s`, alone or inside a list: it is written in milliseconds with its logical type, so that every reader finds a timestamp of the same instant. The Arrow schema of the metadata keeps the unit `s`, and `accipiter receipt verify` (RCP-7.4) takes the unit from there, because the fingerprint is that of the result.
- **JOB-5.3.** The file carries its receipt inside (RCP-7): that of the job, signed when the last row was read. Each download also has its own record and receipt (JOB-3.3), which is not in the file.
- **JOB-5.4.** The download requires the token of the owner, passes through JOB-3 and is recorded in the audit log with the purpose `export_download` (AUD-2.1a). There are no download links that work without a token.
- **JOB-5.5.** The export has its own maximums of rows and of bytes, which do not exceed those of the lane `background`. Passing them ends the job with the code of each maximum (LIM-6.1, LIM-6.2).
- **JOB-5.6.** The exported file is not stored in the result cache.

## Fields, configuration and codes

| Code | Rule | Class |
|---|---|---|
| `ACC_JOB_EXPORT_FORMAT` | JOB-5.2 | `invalid_request` |

## Test cases

| # | Case | Expected result | Rule |
|---|---|---|---|
| 1 | An export to Parquet | The file contains the receipt | JOB-5.3 |
| 2 | A download with no token | 401 | JOB-5.4 |
| 3 | A download | An `export_download` audit record | JOB-5.4 |
| 4 | An export without `accipiter:export` | 403 | JOB-5.1 |
| 5 | One value of each type of EXE-3, exported to each format and read by a program that is not Accipiter | The same values and types; in Parquet, without the `interval`, and a `timestamp` of seconds has the unit `ms` and the same instant | JOB-5.2a, JOB-5.2b |
| 5a | A result with an `interval`, and one with a list of them, exported to `parquet` and to `arrow` | `failed` with `ACC_JOB_EXPORT_FORMAT`, and nothing reaches the engine; the same values and types | JOB-5.2b |
| 5b | `accipiter receipt verify` with a Parquet file that has a `timestamp` of seconds | `fingerprint: matches` | JOB-5.2b |
| 6 | An export of a result larger than the memory of the process | The memory stays within its margin | JOB-5.2a |
| 7 | An export to `csv` | `ACC_JOB_EXPORT_FORMAT` | JOB-5.2 |
